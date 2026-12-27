// A stamped date over its page, sticky by CSS.

import React from 'react';
import { stampWeekday } from './echoes/echoDates.js';
import { t } from './i18n/index.js';

// `addressed` is the echo margin describing THIS page: the date lifts from --journal-ink-dim to lamp
// and nothing else moves. No weight change and no box of its own — a sticky row that reflowed would
// change the canvas's geometry, and the reading column never moves, at any scroll speed.
export function DayMarker({ date, wordCount = 0, trailing = null, addressed = false }) {
  return (
    <header className={'journal-marker' + (addressed ? ' is-addressed' : '')}>
      <span className="journal-meta">
        {stampWeekday(date)}
        {wordCount > 0 && ` · ${t('journal.canvas.wordCount', { count: wordCount })}`}
        {trailing}
      </span>
    </header>
  );
}
