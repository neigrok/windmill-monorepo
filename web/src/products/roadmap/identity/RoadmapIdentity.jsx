import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { Activity, ChevronLeft, Compass, Download, GitFork, Keyboard, MessagesSquare, MoreHorizontal, Settings, Share, Sparkles } from 'lucide-react';
import { Tooltip } from '../../../design-system';
import { requestNavigation } from '../../../shell/navigation.js';
import { track } from '../../../telemetry/beacon.js';
import { countBucket } from '../../../telemetry/countBucket.js';
import { hueOf } from '../theme.js';
import { FindStep, NewStep, handleMenuKey } from '../board/BoardControls.jsx';
import { usePopoverDismissal } from '../popoverDismissal.js';
import { RoadmapSheet } from './RoadmapSheet.jsx';
import { ViewSwitch } from './ViewSwitch.jsx';
import { DEMO_BYLINE, LABELS, ROADMAP_VERBS, backTo, formatCount, nextChip, progressFigure, progressLabel, reasonLine, upNextCount } from '../copy.js';
import { t } from '../i18n/index.js';
import './identity.css';

const FULL_DESKTOP_QUERY = '(min-width: 1280px)';

// `back` is the tree this one was gone into from, with the way back to it: a chip in the first slot from 744px, a
// chevron with that tree as an eyebrow over the title on a phone. `onCoach(entry, { opener, transaction })` opens Coach
// from the row, the tablet's More and the phone's sheet, where the room has one, in Ask AI's place; `coachOpen` says it
// shows, and `docked` that it stands beside the room, which then folds as its 1024 to 1279 width does whatever the window's.
export function RoadmapIdentity({
  band, view, role, title, loading = false, back = null, switcher, recovery = null, progress, onSwitchView, graphUnavailable = false, onGraphUnavailable, guide = null, sheetGuide = null, guideOpen = false, find, next,
  onAskAI, onCoach = null, coachOpen = false, docked = false, onShare, onNewStep, onExport, onSettings, onShortcuts, onFork, sheet, onBottom, onActivity, activityOpen = false,
}) {
  const bar = useRef(null);
  const titleButton = useRef(null);
  const moreButton = useRef(null);
  const nextButton = useRef(null);
  const moreBox = useRef(null);
  const nextBox = useRef(null);
  const [wideWindow, setWideWindow] = useState(() => typeof window !== 'undefined' && window.matchMedia(FULL_DESKTOP_QUERY).matches);
  const fullDesktop = wideWindow && !docked;
  const [overlay, setOverlay] = useState(null);
  const phone = band === 'phone';
  const owner = role === 'owner';
  const tablet = band === 'tablet';
  const desktop = band === 'desktop';
  const context = `${band}:${view}:${role}`;
  const nextAvailable = !phone && owner && view === 'tree' && next?.count > 0;
  const sheetAvailable = phone && owner && sheet !== null && sheet !== undefined && title !== undefined;
  const menuItems = [
    ...(tablet ? [
      { verb: 'askAI', label: ROADMAP_VERBS.askAI, icon: Sparkles, key: '⌘K', act: onAskAI },
      { verb: 'coach', label: t('roadmap.coach.title'), icon: MessagesSquare, key: '⌘K', quiet: true, act: onCoach && (() => onCoach('more', { opener: moreButton.current })) },
      { verb: 'share', label: ROADMAP_VERBS.shareRoadmap, icon: Share, act: onShare },
    ] : []),
    { verb: 'activity', label: ROADMAP_VERBS.activity, icon: Activity, key: 'A', act: onActivity },
    { verb: 'export', label: ROADMAP_VERBS.export, icon: Download, act: onExport },
    { verb: 'settings', label: ROADMAP_VERBS.settings, icon: Settings, act: onSettings },
    { verb: 'shortcuts', label: ROADMAP_VERBS.keyboardShortcuts, icon: Keyboard, key: '?', act: onShortcuts },
  ].filter((item) => item.act);
  const moreAvailable = !phone && owner && menuItems.length > 0;
  const available = { more: moreAvailable, next: nextAvailable, sheet: sheetAvailable };
  const open = overlay?.context === context && available[overlay.kind] ? overlay.kind : null;

  useEffect(() => {
    const media = window.matchMedia(FULL_DESKTOP_QUERY);
    const change = () => setWideWindow(media.matches);
    change();
    media.addEventListener('change', change);
    return () => media.removeEventListener('change', change);
  }, []);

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
    if (overlay.kind === 'next') track('roadmap_whats_next', { step: 'close', count: countBucket(overlay.count) });
    setOverlay(null);
    if (document.activeElement === document.body) {
      const title = titleButton.current;
      const selectedView = bar.current.querySelector('[aria-pressed="true"]');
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

  const verb = (name, door = 'row') => track('roadmap_verb', {
    verb: name, door, view: view === 'tree' ? 'graph' : 'board', band,
  });
  const close = useCallback((outcome = 'close', restoreFocus = true) => {
    if (overlay?.kind === 'next') track('roadmap_whats_next', { step: outcome, count: countBucket(overlay.count) });
    flushSync(() => setOverlay(null));
    if (!restoreFocus) return;
    const triggers = { sheet: titleButton, more: moreButton, next: nextButton };
    triggers[overlay?.kind]?.current?.focus();
  }, [overlay]);
  usePopoverDismissal({
    open: open === 'more' || open === 'next',
    root: open === 'more' ? moreBox : nextBox,
    onClose: close,
  });

  useLayoutEffect(() => {
    if (open === 'more') moreBox.current.querySelector('[role="menuitem"]')?.focus();
    if (open === 'next') nextBox.current.querySelector('.st-roadmap-next-card')?.focus();
  }, [open]);

  const toggle = (kind) => {
    if (open === kind) {
      close();
      return;
    }
    if (kind === 'sheet') track('roadmap_sheet', { step: 'open' });
    else verb(kind);
    if (kind === 'next') track('roadmap_whats_next', { step: 'open', count: countBucket(next.count) });
    setOverlay({ kind, context, ...(kind === 'next' ? { count: next.count } : {}) });
  };

  const showSwitcher = title !== undefined && !sheetAvailable && !phone && owner && !!switcher;
  const showHeading = title !== undefined && !sheetAvailable && !showSwitcher;
  const eyebrow = back && phone ? <span className="st-roadmap-eyebrow" aria-hidden>{back.title}</span> : null;

  return (
    <div
      ref={bar}
      tabIndex={-1}
      className={`st-roadmap-identity st-roadmap-identity--${band}${!phone && !fullDesktop ? ' st-roadmap-identity--folded' : ''}${tablet && view === 'board' && recovery ? ' st-roadmap-identity--recovery' : ''}`}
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
            aria-label={title} aria-haspopup="dialog" aria-expanded={open === 'sheet'} onClick={() => toggle('sheet')}>
            {eyebrow}
            {title}
          </button>
        )}
        {tablet && view === 'board' && recovery}
        {showSwitcher && <div className="st-roadmap-switcher">{switcher}</div>}
        {showHeading && <h1 ref={titleButton} tabIndex={-1} className={`st-roadmap-title${eyebrow ? ' st-roadmap-title--from' : ''}`} title={title}>{eyebrow}{title}</h1>}
      </div>
      {role === 'demo' && !phone && <span className="st-roadmap-sample">{DEMO_BYLINE.wide}</span>}
      {title !== undefined && progress && (
        <span className="st-roadmap-progress" aria-label={progressLabel(progress)}>
          {progressFigure({ ...progress, compact: phone })}
        </span>
      )}
      {onSwitchView && <ViewSwitch view={view} onSwitch={onSwitchView} phone={phone} tooltip={desktop} graphUnavailable={graphUnavailable} onGraphUnavailable={onGraphUnavailable} />}
      {!phone && guide}
      {!phone && <>
        <div className="st-roadmap-space" />
        {find && <FindStep {...find} folded={!fullDesktop} tooltip={desktop} onExpand={() => verb('find')} />}
        {owner && !tablet && onAskAI && (
          <RowButton
            tooltip={desktop}
            label={ROADMAP_VERBS.askAI}
            icon={Sparkles}
            expanded={fullDesktop}
            keycap={fullDesktop ? '⌘K' : null}
            brand
            onClick={() => {
              verb('askAI');
              onAskAI();
            }}
          />
        )}
        {(!owner || !tablet) && onCoach && (
          <RowButton
            tooltip={desktop}
            label={t('roadmap.coach.title')}
            icon={MessagesSquare}
            expanded={fullDesktop}
            keycap={fullDesktop ? '⌘K' : null}
            brand
            coach={coachOpen}
            onClick={(event) => onCoach('row', { opener: event.currentTarget })}
          />
        )}
        {nextAvailable && <div ref={nextBox} className="st-roadmap-popover-anchor">
          <Tooltip label={nextChip(next)} side="bottom" disabled={!desktop || open === 'next'}>
            <button
              ref={nextButton}
              type="button"
              className="st-roadmap-chip"
              aria-label={nextChip(next)}
              aria-expanded={open === 'next'}
              aria-haspopup="dialog"
              onClick={() => toggle('next')}
            >
              <Compass size={20} aria-hidden />
              <span>{tablet ? formatCount(next.count) : nextChip(next)}</span>
            </button>
          </Tooltip>
          {open === 'next' && <div className="st-roadmap-next" role="dialog" aria-label={upNextCount(next)}>
            <h2>{upNextCount(next)}</h2>
            <div className="st-roadmap-next-list" tabIndex={-1}>
              {next.cards.map((card) => {
                const reason = reasonLine(card);
                const kind = hueOf(card.step.color);
                return (
                  <button
                    key={card.id}
                    className="st-roadmap-next-card"
                    type="button"
                    style={{ '--roadmap-kind': kind.base }}
                    onClick={() => {
                      close('pick');
                      next.onOpen(card.id);
                    }}
                  >
                    <span className="st-roadmap-next-rail" aria-hidden />
                    <span className="st-roadmap-next-content">
                      <span className="st-roadmap-next-title">{card.step.label}</span>
                      {reason && <span className="st-roadmap-next-reason">{reason}</span>}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>}
        </div>}
        {(!owner || !tablet) && onShare && (
          <RowButton tooltip={desktop} label={ROADMAP_VERBS.share} icon={Share} onClick={() => {
            verb('share');
            onShare();
          }} />
        )}
        {owner && onNewStep && (
          <Tooltip label={LABELS.newStep} side="bottom" disabled={!desktop}>
            <NewStep compact={tablet} onClick={() => {
              verb('newStep');
              onNewStep();
            }} />
          </Tooltip>
        )}
        {!owner && onFork && (
          <RowButton tooltip={desktop} label={ROADMAP_VERBS.fork} icon={GitFork} expanded primary onClick={() => {
            verb('fork');
            onFork();
          }} />
        )}
        {moreAvailable && <div ref={moreBox} className="st-roadmap-popover-anchor">
          <Tooltip label={ROADMAP_VERBS.more} side="bottom" disabled={!desktop || open === 'more'}>
            <button
              ref={moreButton}
              data-roadmap-more
              type="button"
              className="st-roadmap-icon"
              aria-label={ROADMAP_VERBS.more}
              aria-haspopup="menu"
              aria-expanded={open === 'more'}
              aria-pressed={activityOpen}
              onClick={() => toggle('more')}
            >
              <MoreHorizontal size={20} aria-hidden />
            </button>
          </Tooltip>
          {open === 'more' && <div
            className="st-roadmap-menu"
            role="menu"
            aria-label={ROADMAP_VERBS.more}
            onKeyDown={(event) => handleMenuKey(event, {
              root: moreBox.current, onTab: close,
            })}
          >
            {menuItems.map((item) => (
              <button key={item.verb} type="button" role="menuitem" onClick={() => {
                const run = (tx) => {
                  if (!item.quiet) verb(item.verb, 'more');
                  close();
                  return item.act(tx);
                };
                if (item.verb === 'settings') return requestNavigation({ key: 'row:settings', run });
                return run();
              }}>
                <item.icon size={20} aria-hidden />
                <span>{item.label}</span>
                {item.key && <kbd className="st-board-keycap" aria-hidden>{item.key}</kbd>}
              </button>
            ))}
          </div>}
        </div>}
      </>}
      {open === 'sheet' && (
        <RoadmapSheet
          sheet={sheet}
          guide={sheetGuide}
          guideOpen={guideOpen}
          view={view}
          band={band}
          onAskAI={onAskAI}
          onCoach={onCoach}
          onShare={onShare}
          onExport={onExport}
          onSettings={onSettings}
          onClose={close}
        />
      )}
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
    (bar.current.querySelector('[aria-pressed="true"]') ?? bar.current).focus();
  }, []);

  return (
    <div ref={bar} tabIndex={-1} className="st-roadmap-identity-fallback">
      {onSwitchView && <ViewSwitch view={view} onSwitch={onSwitchView} phone={phone} graphUnavailable={graphUnavailable} onGraphUnavailable={onGraphUnavailable} />}
    </div>
  );
}

// `coach` marks the button that opens Coach, with whether Coach shows, which the button says: where Coach closes, focus
// returns to the button, and while Coach shows the button, which the docking moves from under the pointer, names itself
// in no tooltip.
function RowButton({ label, tooltip, icon: Icon, expanded = false, primary = false, brand = false, keycap, coach, onClick }) {
  const classes = [expanded ? 'st-roadmap-chip' : 'st-roadmap-icon'];
  if (primary) classes.push('st-roadmap-fork');
  if (brand) classes.push('st-roadmap-ask');
  return (
    <Tooltip label={label} side="bottom" disabled={!tooltip || coach === true}>
      <button type="button" className={classes.join(' ')} aria-label={label} aria-expanded={coach} data-roadmap-coach={coach === undefined ? undefined : ''} onClick={onClick}>
        <Icon size={20} aria-hidden />
        {expanded && <span>{label}</span>}
        {keycap && <kbd className="st-board-keycap" aria-hidden>{keycap}</kbd>}
      </button>
    </Tooltip>
  );
}
