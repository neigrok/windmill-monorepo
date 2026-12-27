// An echo beside its page, where the window has a margin: a note at the page's date line that scrolls with it. At rest it
// takes one line more than the page, so it never reaches the next date, and counts what it leaves out. A pointer or the
// keyboard's focus opens it over the empty margin, and no writing moves for either.

import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { hasProvenance, Passage, PassageDays } from './Passage.jsx';
import { t } from '../i18n/index.js';

const READ_WHOLE = 2;   // passages an open note gives whole; past them it is a run of dates

// `textRef` is the page's writing, which the note at rest is measured against.
export function EchoNote({ echoes, page, textRef }) {
  const noteRef = useRef(null);
  const [isOpen, setOpen] = useState(false);
  const lines = useLineCount(textRef);
  const { day, matches } = page;
  const [lead] = matches;
  const drawn = matches.slice(0, isOpen ? READ_WHOLE : 1);
  const others = matches.length - 1;
  const isLeadNew = echoes.hasArrived(day, lead);
  const landings = echoes.landingsOn(day);

  const open = () => {
    setOpen(true);
    echoes.tellOpened(day);
  };
  const walk = (match) => {
    setOpen(false);
    echoes.walkTo(day, match);
  };

  useEffect(() => {
    if (!isOpen) return undefined;
    const leave = (event) => { if (!noteRef.current.contains(event.target)) setOpen(false); };
    const dismiss = (event) => { if (event.key === 'Escape') setOpen(false); };
    document.addEventListener('pointerdown', leave);
    document.addEventListener('focusin', leave);
    document.addEventListener('keydown', dismiss);
    return () => {
      document.removeEventListener('pointerdown', leave);
      document.removeEventListener('focusin', leave);
      document.removeEventListener('keydown', dismiss);
    };
  }, [isOpen]);

  // The keyboard's focus alone opens it or holds it open: a press leaves focus on a button the pointer has long left.
  const focused = (event) => { if (event.target.matches(':focus-visible')) open(); };
  const entered = (event) => { if (event.pointerType !== 'touch') open(); };
  const exited = (event) => {
    if (event.pointerType !== 'touch' && !noteRef.current.querySelector(':focus-visible')) setOpen(false);
  };

  return (
    <aside
      ref={noteRef}
      role="note"
      className={'je-note' + (isOpen ? ' is-open' : '')}
      aria-label={t('journal.echoes.panel')}
      style={{ '--je-lines': Math.max(1, lines + (hasProvenance(lead) ? 0 : 1)) }}
      onFocus={focused}
      onPointerEnter={entered}
      onPointerLeave={exited}
    >
      {drawn.map((match, index) => (
        <Passage
          key={match.day}
          match={match}
          pageDay={day}
          isNew={index === 0 && isLeadNew}
          count={index === 0 && others > 0 && (
            <span key={landings} className={'je-note-more' + (landings > 0 && !isLeadNew ? ' je-new' : '')}>
              {t('journal.echoes.more', { count: others })}
            </span>
          )}
          onPress={() => (isOpen ? walk(match) : open())}
          answers={isOpen ? {
            onUseful: () => echoes.markUseful(day, match),
            onNotUseful: () => echoes.retireMatch(day, match),
          } : null}
        />
      ))}
      {isOpen && matches.length > READ_WHOLE && <PassageDays matches={matches.slice(READ_WHOLE)} pageDay={day} onPress={walk} />}
    </aside>
  );
}

// How many lines the writing in `textRef` takes, as it is laid out now.
function useLineCount(textRef) {
  const [lines, setLines] = useState(1);
  useLayoutEffect(() => {
    const text = textRef.current;
    const measure = () => setLines(Math.max(1, Math.round(text.clientHeight / parseFloat(getComputedStyle(text).lineHeight))));
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(text);
    return () => observer.disconnect();
  }, [textRef]);
  return lines;
}
