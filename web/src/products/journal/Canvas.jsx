// The canvas — one continuous scroll, oldest at the top, today at the bottom.

import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { usePages } from './usePages.js';
import { DayMarker } from './DayMarker.jsx';
import { ScaleStrip } from './ScaleStrip.jsx';
import { PageEchoes } from './echoes/PageEchoes.jsx';
import { writerTookTheScroll } from './openingGesture.js';
import { proseRuns } from './links.js';
import { TalkElsewhere } from './talk/Talk.jsx';
import { t } from './i18n/index.js';
import { FORMAT_LOCALE, capitalized } from '../../platform/i18n/index.js';

const MONTH_YEAR = new Intl.DateTimeFormat(FORMAT_LOCALE, { month: 'long', year: 'numeric' });

const SETTLE_FRAMES = 6;   // how long a flight keeps correcting while the canvas grows under it

// Every way a writer can take the scroll off the opening canvas. A scroll event is not one of them.
const GESTURES = ['wheel', 'touchstart', 'pointerdown', 'keydown'];

// Today's page while a take writes it: its text, the words still arriving cut out, as the field holds it and assistive technology
// reads it; the paint shows them dim.
function settledText(page) {
  let text = '';
  let from = 0;
  for (const [lo, hi] of page.unsettled) {
    text += page.text.slice(from, lo);
    from = hi;
  }
  return (text + page.text.slice(from)).trimEnd();
}

function wordCount(body) {
  const trimmed = body.trim();
  return trimmed ? trimmed.split(/\s+/).length : 0;
}

const WHY_LINE = t('journal.canvas.scalesWhy');
const WHY_READ_MS = 2500;

export function Canvas({ focusDate = null, flyTo = null, echoes = null, talk = null }) {
  const {
    today, history, recoveries, loading, firstRun, readState,
    body: typedBody, mood, energy, saveState, saveTick,
    setBody, setMood, setEnergy, scalesInvitation, retire, settle,
  } = usePages();
  // While a take runs the page is the one Talk shows, its arriving words in the paint alone; once it ends, its words are lit for as
  // long as Undo is offered and the page is as the take left it. While Talk holds the page it takes no typing and no scale.
  const talkPage = talk?.snapshot?.page ?? null;
  const taking = talk?.running === true && talkPage !== null;
  const body = taking ? settledText(talkPage) : typedBody;
  const painted = taking ? talkPage.text : typedBody;
  const lit = !taking && talk?.snapshot?.offersUndo && talkPage?.passage && talkPage.text === typedBody
    ? { lo: talkPage.passage[0], hi: talkPage.passage[1] } : null;
  const holdsPage = loading || talk?.holdsPage === true;

  const scrollRef = useRef(null);
  const textareaRef = useRef(null);
  const columnRef = useRef(null);
  const openingRef = useRef(true);   // the canvas is still opening — the position is ours to take
  const focusedRef = useRef(false);
  const widthRef = useRef(0);        // the composer's last measured width, so a re-wrap is visible
  const bornSet = useRef(null); // the dates present at first paint — these never animate
  const [highlight, setHighlight] = useState(null); // { day, lo, hi } — a search hit, lit for a beat

  if (!loading && !bornSet.current) {
    bornSet.current = new Set(history.map((page) => page.day));
    bornSet.current.add(today);
  }
  const isBorn = (date) => (bornSet.current ? !bornSet.current.has(date) : false);

  const dayElement = (date) => scrollRef.current?.querySelector(`[data-date="${date}"]`) ?? null;

  const scrollToDay = (date, block = 'start') => {
    const el = dayElement(date);
    if (el) el.scrollIntoView({ block });
  };

  // Echoes measure inside this canvas from outside it: it hands them the scroller, the day lookup, and
  // the answer to ONE question about a day row — where its date stamp is on screen — which is what the
  // margin's tie aims at. A question and not a node, so this canvas stays free to move `.journal-meta`
  // without breaking a mark drawn somewhere else entirely.
  const { holdCanvas } = echoes || {};
  useEffect(() => {
    if (!holdCanvas) return undefined;
    const stampRect = (date) => dayElement(date)?.querySelector('.journal-meta')?.getBoundingClientRect() ?? null;
    holdCanvas({ scroller: scrollRef.current, dayElement, stampRect });
    return () => holdCanvas(null);
  }, [holdCanvas]);

  // Talk hears the room while it is open: it hands over what was typed before Talk writes the page, and a take that opens lifts the
  // first-run note as a keystroke does.
  const settleRef = useRef(settle);
  settleRef.current = settle;
  const retireRef = useRef(retire);
  retireRef.current = retire;
  const driver = talk?.driver ?? null;
  useEffect(() => driver?.attach({ settle: () => settleRef.current(), takeBegan: () => retireRef.current('placeholder') }), [driver]);

  const why = scalesInvitation && mood == null ? WHY_LINE : null;
  useEffect(() => {
    if (!why) return;
    const timer = setTimeout(() => retireRef.current?.('scales'), WHY_READ_MS);
    return () => clearTimeout(timer);
  }, [why]);

  // Grow the composer to its content before the position below measures the bottom — on a change of
  // WIDTH as well as of text. The echo gutter opening re-wraps every line the field holds,
  // and lines a field is too short to show are lines the foot is measured short by.
  const sizeToContent = () => {
    const ta = textareaRef.current;
    if (!ta) return;
    const composer = ta.parentElement;
    // Keep the scroll extent intact while the field collapses for measurement.
    composer.style.minHeight = `${ta.offsetHeight}px`;
    ta.style.height = 'auto';
    // The paint holds a take's arriving words, which the field does not.
    ta.style.height = `${Math.max(ta.scrollHeight, ta.nextElementSibling?.scrollHeight ?? 0)}px`;
    composer.style.minHeight = '';
    widthRef.current = ta.clientWidth;
  };
  useLayoutEffect(sizeToContent, [painted]);

  // Taken in a layout effect before paint, and again on every resize: a cold load lays out several times
  // and a position taken while the scroller has no overflow does nothing. Ends when the writer makes a
  // gesture — see openingGesture.js for why a scroll event cannot be the one that ends it.
  const takePosition = () => {
    const scroller = scrollRef.current;
    if (!openingRef.current || !scroller) return;
    const landed = focusDate ? dayElement(focusDate) : null;
    if (landed) landed.scrollIntoView({ block: 'start' });
    else scroller.scrollTop = scroller.scrollHeight;
  };
  const takeRef = useRef(takePosition);
  takeRef.current = takePosition;

  // A position asked for by the URL re-opens the canvas on it, even if the writer had scrolled.
  useLayoutEffect(() => { openingRef.current = true; }, [focusDate]);

  useLayoutEffect(() => {
    takePosition();
    if (loading || focusDate || focusedRef.current) return;
    focusedRef.current = true;
    textareaRef.current?.focus({ preventScroll: true });
  });

  useEffect(() => {
    const scroller = scrollRef.current;
    if (!scroller) return undefined;
    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(() => {
      const ta = textareaRef.current;
      if (ta && ta.clientWidth !== widthRef.current) sizeToContent();
      takeRef.current();
    });
    // The scroller's own box never changes as days stream in; the column's and the composer's do.
    observer?.observe(scroller);
    if (columnRef.current) observer?.observe(columnRef.current);
    if (textareaRef.current) observer?.observe(textareaRef.current);
    const taken = (event) => {
      if (!openingRef.current) return;
      const insideField = textareaRef.current?.contains(event.target) === true;
      if (writerTookTheScroll({ type: event.type, key: event.key ?? null, insideField })) {
        openingRef.current = false;
      }
    };
    for (const type of GESTURES) scroller.addEventListener(type, taken, { passive: true });
    return () => {
      observer?.disconnect();
      for (const type of GESTURES) scroller.removeEventListener(type, taken);
    };
  }, []);

  // A hit on an earlier day is scrolled to its page; a hit on today lands in the composer with its span
  // selected. The flight re-aims for a few frames instead of firing once.
  useEffect(() => {
    if (!flyTo || loading) return;
    openingRef.current = false;   // a flight is a position the writer asked for
    let cancelled = false;
    const hasSpan = flyTo.lo != null;   // a search hit or an echo lights a span; a picked day just lands
    if (hasSpan) setHighlight(flyTo);
    const aim = (frames) => {
      if (cancelled) return;
      scrollToDay(flyTo.day, 'center');
      if (frames > 0) requestAnimationFrame(() => aim(frames - 1));
    };
    requestAnimationFrame(() => {
      if (cancelled) return;
      aim(SETTLE_FRAMES);
      if (hasSpan && flyTo.day === today && textareaRef.current) {
        const field = textareaRef.current;
        field.focus({ preventScroll: true });
        field.setSelectionRange(flyTo.lo, flyTo.hi);
      }
    });
    const fade = hasSpan ? setTimeout(() => setHighlight(null), 2600) : null;
    return () => { cancelled = true; if (fade) clearTimeout(fade); };
  }, [flyTo, loading, today]);

  const standingOn = focusDate || today;
  // The page the echo margin is describing right now — the hook's own answer, run through the swap, so
  // the row that lights and the panel that names it can never be two different days. Null below the
  // margin's width: with no panel there is nothing addressing a page, so nothing lights one.
  const addressedDay = echoes?.shownDay ?? null;

  const rendered = [];
  let lastMonth = null;
  for (const page of history) {
    const month = page.day.slice(0, 7);
    if (month !== lastMonth) {
      rendered.push(<MonthDivider key={`m-${month}`} iso={page.day} />);
      lastMonth = month;
    }
    const dayHighlight = highlight && highlight.day === page.day ? highlight : null;
    rendered.push(
      <DayBlock
        key={page.day}
        page={page}
        born={isBorn(page.day)}
        highlight={dayHighlight}
        echoes={echoes}
        standing={page.day === standingOn}
        addressed={page.day === addressedDay}
      />,
    );
  }
  const todayMonth = today.slice(0, 7);
  if (todayMonth !== lastMonth) rendered.push(<MonthDivider key={`m-${todayMonth}`} iso={today} />);

  // The device holds the whole journal, so an account that answered shows where it starts; an empty
  // one shows the first run instead.
  const showStart = readState === 'ready' && history.length > 0;

  return (
    <div className="journal-scroll" ref={scrollRef}>
      <div className="journal-column" ref={columnRef}>
        {showStart && <p className="journal-floor-end">{t('journal.canvas.start')}</p>}
        {rendered}

        {readState === 'failed' && (
          <p className="journal-unread">{t('journal.canvas.unread')}</p>
        )}

        {!loading && recoveries.length > 0 && (
          <details className="journal-recoveries">
            <summary>{t('journal.canvas.recovered', { count: recoveries.length })}</summary>
            <p>{t('journal.canvas.recoveredNote')}</p>
            {recoveries.map((draft, index) => (
              <details key={draft.key}>
                <summary>{t('journal.canvas.recoveredDraft', { day: draft.day, number: index + 1 })}</summary>
                <textarea aria-label={t('journal.canvas.recoveredDraftLabel', { number: index + 1, day: draft.day })} readOnly value={draft.body} rows={6} />
                <p>
                  {t('journal.canvas.recoveredScales', {
                    mood: draft.mood ?? t('journal.canvas.notAnswered'),
                    energy: draft.energy ?? t('journal.canvas.notAnswered'),
                    source: draft.source,
                  })}
                </p>
              </details>
            ))}
          </details>
        )}

        <article className="journal-day journal-today" data-date={today}>
          <DayMarker
            date={today}
            wordCount={wordCount(body)}
            isToday
            addressed={today === addressedDay}
            trailing={<SavedNote state={saveState} tick={saveTick} />}
          />
          <div className="journal-page">
            <div className="journal-composer">
              <textarea
                ref={textareaRef}
                className="journal-input"
                rows={1}
                value={body}
                readOnly={holdsPage}
                aria-busy={loading}
                onChange={(event) => { talk?.driver?.dismiss(); setBody(event.target.value); }}
                placeholder={firstRun ? t('journal.canvas.placeholder') : ''}
                aria-label={t('journal.canvas.writeToday')}
                spellCheck
              />
              {/* The field's own glyphs are transparent; these are the ones you read. Same font, same
                  box, same wrapping — so the paint sits exactly on the text the caret is moving through. */}
              <div className="journal-input-paint" aria-hidden="true">
                <Prose text={painted} inert unsettled={taking ? talkPage.unsettled : []} lit={lit} />
              </div>
            </div>
            {talk && <TalkElsewhere talk={talk} />}
            {echoes && <PageEchoes echoes={echoes} day={today} standing={today === standingOn} />}
          </div>
          <ScaleStrip day={today} mood={mood} energy={energy} onMood={holdsPage ? ignore : setMood} onEnergy={holdsPage ? ignore : setEnergy} why={why} />
          {firstRun && <p className="journal-privacy">{t('journal.canvas.privacy')}</p>}
        </article>
      </div>
    </div>
  );
}

function MonthDivider({ iso }) {
  const [year, month] = iso.split('-').map(Number);
  return <div className="journal-month">{capitalized(MONTH_YEAR.format(new Date(year, month - 1, 1)))}</div>;
}

// The writing and its echoes share one positioning context, .journal-page.
function DayBlock({ page, born, highlight = null, echoes = null, standing = false, addressed = false }) {
  return (
    <article className={'journal-day' + (born ? ' journal-born' : '')} data-date={page.day}>
      <DayMarker
        date={page.day}
        mood={page.mood}
        energy={page.energy}
        wordCount={wordCount(page.body)}
        addressed={addressed}
      />
      <div className="journal-page">
        <div className="journal-prose"><Prose text={page.body} highlight={highlight} /></div>
        {echoes && <PageEchoes echoes={echoes} day={page.day} standing={standing} />}
      </div>
    </article>
  );
}

const ignore = () => {};

// The writing, with its links live and the flown-to span lit; under the composer, a take's arriving words dim and its passage lit
// while Undo is offered. All are ranges over the same text, so one pass of runs settles them together rather than one wrapping the
// other.
function Prose({ text, highlight = null, inert = false, unsettled = [], lit = null }) {
  return proseRuns(text, { highlight, unsettled, lit }).map((run) => {
    let painted = run.marked ? <mark className="journal-highlight">{run.text}</mark> : run.text;
    if (run.unsettled) painted = <span className="journal-talk-unsettled">{painted}</span>;
    if (run.lit) painted = <mark className="journal-talk-lit">{painted}</mark>;
    if (!run.href) return <React.Fragment key={run.lo}>{painted}</React.Fragment>;
    // Under the composer the anchor is paint, not a target: the caret has to be able to land in a URL
    // to fix a typo in it, and a click that opened a tab instead would make that impossible.
    if (inert) return <span key={run.lo} className="journal-link">{painted}</span>;
    return (
      <a key={run.lo} className="journal-link" href={run.href} target="_blank" rel="noreferrer noopener nofollow">
        {painted}
      </a>
    );
  });
}

// One line per write, naming where the words actually are.
const SAVE_NOTES = {
  saved: t('journal.canvas.saved'),
  device: t('journal.canvas.savedOnDevice'),
  offline: t('journal.canvas.offline'),
  unsaved: t('journal.canvas.unsaved'),
  // Settled on any refusal the server will repeat, not only on a page that is too long.
  refused: t('journal.canvas.refused'),
};

function SavedNote({ state, tick }) {
  const [visible, setVisible] = useState(false);
  useEffect(() => {
    if (tick === 0) return undefined;
    setVisible(true);
    // `refused` is the one state nothing retries, so it stays until the next save changes the answer.
    if (state === 'refused') return undefined;
    const timer = setTimeout(() => setVisible(false), 2200);
    return () => clearTimeout(timer);
  }, [tick, state]);
  return <span className={'journal-saved' + (visible ? ' is-on' : '')}> · {SAVE_NOTES[state] ?? SAVE_NOTES.saved}</span>;
}
