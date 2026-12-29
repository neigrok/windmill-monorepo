// An older passage, wherever it is drawn: the day it came from and how far back that is, its words, and the reader's
// answer, which lives on the server. The words are the press target: they go to their page.

import React from 'react';
import { distanceStamp, stampBeside, stampDay } from './echoDates.js';
import { t } from '../i18n/index.js';

// `count` stands at the end of the date's line; `answers` are the reader's two, or null where the passage is only read.
export function Passage({ match, pageDay, isNew = false, count = null, onPress, answers = null }) {
  return (
    <div className={'je-passage' + (isNew ? ' je-new' : '')}>
      <p className="je-passage-date">
        <span>{stampDay(match.day)} · {distanceStamp(match.day, pageDay)}</span>
        {count}
      </p>
      <button type="button" className="je-passage-open" onClick={onPress}>
        <span className="je-passage-text">{match.text}</span>
        <Provenance match={match} />
      </button>
      {answers && <Verdict match={match} {...answers} />}
    </div>
  );
}

// Whether a passage says more than its words: that it is not the writer's own, or how it was written.
export function hasProvenance(match) {
  return match.isSelf === false || match.source === 'spoken';
}

function Provenance({ match }) {
  if (!hasProvenance(match)) return null;
  return <span className="je-passage-note">{match.isSelf === false ? t('journal.echoes.copied') : t('journal.echoes.spoken')}</span>;
}

// Asked of the passage, not the page. "Not useful" takes it off the page and asks nothing further.
function Verdict({ match, onUseful, onNotUseful }) {
  return (
    <span className="je-verdict">
      <button
        type="button"
        className={'je-verdict-mark' + (match.useful ? ' is-held' : '')}
        aria-pressed={Boolean(match.useful)}
        onClick={onUseful}
      >
        {t('journal.echoes.useful')}
      </button>
      <button type="button" className="je-verdict-mark" onClick={onNotUseful}>
        {t('journal.echoes.notUseful')}
      </button>
    </span>
  );
}

// The passages past those that are read whole, as one run of the days they came from.
export function PassageDays({ matches, pageDay, onPress }) {
  return (
    <p className="je-days">
      {matches.map((match, index) => (
        <React.Fragment key={match.day}>
          {index > 0 && <span aria-hidden="true"> · </span>}
          <button type="button" className="je-day" onClick={() => onPress(match)}>{stampBeside(match.day, pageDay)}</button>
        </React.Fragment>
      ))}
    </p>
  );
}
