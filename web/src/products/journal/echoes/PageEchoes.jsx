// A page's echoes where the window has no margin: their count waits on the date line, and a press opens the passages under
// the page.

import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Passage } from './Passage.jsx';
import { t } from '../i18n/index.js';

export function EchoCount({ echoes, page }) {
  const { day, matches } = page;
  const isOpen = echoes.openDay === day;
  const landings = echoes.landingsOn(day);
  return (
    <button
      type="button"
      key={landings}
      className={'je-count' + (landings > 0 ? ' je-new' : '')}
      aria-expanded={isOpen}
      aria-label={t('journal.echoes.passagesBehind', { count: matches.length })}
      onClick={() => (isOpen ? echoes.closeInk() : echoes.openInk(day))}
    >
      <span className="je-count-face" aria-hidden="true">{matches.length}</span>
    </button>
  );
}

export function EchoInk({ echoes, page }) {
  const inkRef = useRef(null);
  const { day, matches } = page;

  // The first passage comes into view and no more, so the page it belongs to stays where it is read.
  useLayoutEffect(() => { inkRef.current.querySelector('.je-passage').scrollIntoView({ block: 'nearest' }); }, []);

  return (
    <div className="je-ink" ref={inkRef}>
      {matches.map((match) => (
        <Passage
          key={match.day}
          match={match}
          pageDay={day}
          onPress={() => echoes.walkTo(day, match)}
          answers={{
            onUseful: () => echoes.markUseful(day, match),
            onNotUseful: () => echoes.retireMatch(day, match),
          }}
        />
      ))}
    </div>
  );
}

// An arrival draws itself in slowly and says nothing, so one region says what stands beside the page now, once and in the
// count's own words.
export function EchoLive({ arrival }) {
  const [said, setSaid] = useState('');
  useEffect(() => {
    if (!arrival) return undefined;
    // Emptied first: a second arrival of the same count would otherwise change nothing, and be told to nobody.
    setSaid('');
    const speak = setTimeout(() => setSaid(t('journal.echoes.passagesBehind', { count: arrival.count })), 60);
    return () => clearTimeout(speak);
  }, [arrival]);
  return <p className="je-live" aria-live="polite">{said}</p>;
}
