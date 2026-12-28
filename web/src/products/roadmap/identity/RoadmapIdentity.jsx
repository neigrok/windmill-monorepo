import React, { createContext, useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { ChevronDown, ChevronLeft } from 'lucide-react';
import { track } from '../../../telemetry/beacon.js';
import { FindStep } from '../board/BoardControls.jsx';
import { RoadmapSheet } from './RoadmapSheet.jsx';
import { ViewSwitch } from './ViewSwitch.jsx';
import { CHOSEN_VIEW } from '../room/useRoomView.js';
import { DEMO_BYLINE, backTo, formatCount, progressLabel } from '../copy.js';
import './identity.css';

// The tools at the row's end from 744px, Find then `display`, once they stand on the page. They take only the room the row
// leaves the title, the progress and the view switch.
export const RowTools = createContext(null);

// The room's row as I.01 and I.02 draw it: the way `back`, the title, a visitor's `guide`, progress, the view switch, then
// from 744px the tools: Find and `display` (Display ⌄ with the Board's kind chips); the room's verbs are the head's. Below
// `fullDesktop`, the room's reading of its own width, Find folds to an icon.
export function RoadmapIdentity({
  band, fullDesktop = false, view, role, title, loading = false, back = null, switcher, recovery = null, progress, onSwitchView,
  graphUnavailable = false, onGraphUnavailable, guide = null, sheetGuide = null, guideOpen = false, filing = null, find, display = null, sheet, onBottom,
}) {
  const bar = useRef(null);
  const [tools, setTools] = useState(null);
  const titleButton = useRef(null);
  const [overlay, setOverlay] = useState(null);
  const phone = band === 'phone';
  const owner = role === 'owner';
  const tablet = band === 'tablet';
  const desktop = band === 'desktop';
  const context = `${band}:${view}:${role}`;
  const sheetAvailable = phone && owner && sheet !== null && sheet !== undefined && title !== undefined;
  const open = overlay?.context === context && sheetAvailable ? overlay.kind : null;

  useLayoutEffect(() => {
    if (!onBottom) return undefined;
    const report = () => onBottom(bar.current.offsetTop + bar.current.offsetHeight);
    report();
    const observer = new ResizeObserver(report);
    observer.observe(bar.current, { box: 'border-box' });
    window.addEventListener('resize', report);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', report);
    };
  }, [onBottom]);

  useLayoutEffect(() => {
    if (!overlay || open) return;
    setOverlay(null);
    if (document.activeElement === document.body) {
      const title = titleButton.current;
      const selectedView = bar.current.querySelector(CHOSEN_VIEW);
      const firstControl = bar.current.querySelector('button, input');
      if (title) {
        title.focus();
        return;
      }
      if (selectedView) {
        selectedView.focus();
        return;
      }
      (firstControl ?? bar.current).focus();
    }
  }, [overlay, open]);

  const verb = (name) => track('roadmap_verb', {
    verb: name, door: 'row', view: view === 'tree' ? 'graph' : 'board', band,
  });
  const close = useCallback(() => {
    flushSync(() => setOverlay(null));
    titleButton.current?.focus();
  }, []);

  const toggleSheet = () => {
    if (open === 'sheet') {
      close();
      return;
    }
    track('roadmap_sheet', { step: 'open' });
    setOverlay({ kind: 'sheet', context });
  };

  const showSwitcher = title !== undefined && !sheetAvailable && !phone && owner && !!switcher;
  const showHeading = title !== undefined && !sheetAvailable && !showSwitcher;
  const eyebrow = back && phone ? <span className="st-roadmap-eyebrow" aria-hidden>{back.title}</span> : null;

  return (
    <div
      ref={bar}
      tabIndex={-1}
      className={`st-roadmap-identity st-roadmap-identity--${band}${!phone && !fullDesktop ? ' st-roadmap-identity--folded' : ''}`}
      data-role={role}
      data-view={view}
    >
      {role === 'demo' && phone && <span className="st-roadmap-sample">{DEMO_BYLINE.phone}</span>}
      {back && title !== undefined && (
        <button type="button" className={`st-roadmap-back st-roadmap-back--${phone ? 'phone' : 'wide'}`} aria-label={backTo({ screen: back.title })} onClick={back.onBack}>
          <ChevronLeft size={phone ? 20 : 16} strokeWidth={1.66667} absoluteStrokeWidth aria-hidden />
          {!phone && <span>{back.title}</span>}
        </button>
      )}
      <div className="st-roadmap-context">
        {tablet && view === 'board' && loading && title === undefined && <span className="st-roadmap-title-skeleton" aria-hidden />}
        {sheetAvailable && (
          <button ref={titleButton} className={`st-roadmap-title st-roadmap-title-button${eyebrow ? ' st-roadmap-title--from' : ''}`} type="button"
            aria-label={title} aria-haspopup="dialog" aria-expanded={open === 'sheet'} onClick={toggleSheet}>
            {eyebrow}
            <span className="st-roadmap-title-words">
              <span className="st-roadmap-title-name">{title}</span>
              <ChevronDown size={16} aria-hidden />
            </span>
          </button>
        )}
        {tablet && view === 'board' && recovery}
        {showSwitcher && <div className="st-roadmap-switcher">{switcher}</div>}
        {showHeading && <h1 ref={titleButton} tabIndex={-1} className={`st-roadmap-title${eyebrow ? ' st-roadmap-title--from' : ''}`} title={title}>{eyebrow}{title}</h1>}
      </div>
      {title !== undefined && guide}
      {role === 'demo' && !phone && <span className="st-roadmap-sample">{DEMO_BYLINE.wide}</span>}
      {title !== undefined && progress && (
        <span className="st-roadmap-progress" aria-label={progressLabel(progress)}>
          <span className="st-roadmap-progress-done">{formatCount(progress.done, { compact: phone })}</span>
          {` / ${formatCount(progress.total, { compact: phone })}`}
        </span>
      )}
      {onSwitchView && <ViewSwitch view={view} onSwitch={onSwitchView} phone={phone} graphUnavailable={graphUnavailable} onGraphUnavailable={onGraphUnavailable} />}
      {!phone && (
        <RowTools.Provider value={tools}>
          <div ref={setTools} className="st-roadmap-tools">
            {find && <FindStep {...find} folded={!fullDesktop} tooltip={desktop} onExpand={() => verb('find')} />}
            {display}
          </div>
        </RowTools.Provider>
      )}
      {open === 'sheet' && <RoadmapSheet sheet={sheet} guide={sheetGuide} guideOpen={guideOpen} filing={filing} band={band} onClose={close} />}
    </div>
  );
}

// A row that crashed leaves its switch at its position: the Shell carries the way home, and the camera lives on its own.
export function RoadmapIdentityFallback({ view, phone, onSwitchView, onBottom, graphUnavailable = false, onGraphUnavailable }) {
  const bar = useRef(null);

  useLayoutEffect(() => {
    const report = () => onBottom(bar.current.offsetTop + bar.current.offsetHeight);
    report();
    const observer = new ResizeObserver(report);
    observer.observe(bar.current, { box: 'border-box' });
    return () => observer.disconnect();
  }, [onBottom]);

  useEffect(() => {
    (bar.current.querySelector(CHOSEN_VIEW) ?? bar.current).focus();
  }, []);

  return (
    <div ref={bar} tabIndex={-1} className="st-roadmap-identity-fallback">
      {onSwitchView && <ViewSwitch view={view} onSwitch={onSwitchView} phone={phone} graphUnavailable={graphUnavailable} onGraphUnavailable={onGraphUnavailable} />}
    </div>
  );
}
