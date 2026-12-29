// A stamped date over its page, sticky by CSS, with whatever waits at the line's end.

import React from 'react';
import { stampWeekday } from './echoes/echoDates.js';
import { t } from './i18n/index.js';

export function DayMarker({ date, wordCount = 0, trailing = null, children }) {
  return (
    <header className="journal-marker">
      <span className="journal-meta">
        {stampWeekday(date)}
        {wordCount > 0 && ` · ${t('journal.canvas.wordCount', { count: wordCount })}`}
        {trailing}
      </span>
      {children}
    </header>
  );
}
