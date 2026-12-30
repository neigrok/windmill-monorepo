// §6 Kept on this browser (flow 49). From 1024px it is a dialog over the room: the list, and beside it the change it has
// selected, with Discard and Copy; Discard asks in a popover anchored to it. Below, it is a page under the shell head:
// the list with its count, a page for each change with its acts in a reach band at the thumb, and Discard asking in a
// bottom sheet. The list closes when its last change goes; opened with nothing in it, it says so.

import React, { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { createPortal } from 'react-dom';
import { ArrowLeft, ChevronRight, Lock, Pencil, Trash2, X } from 'lucide-react';
import { Button } from '../../../design-system';
import { wrapTab } from '../../../design-system/feedback/dialogFocus.js';
import { useAppearance } from '../../../shell/useAppearance.js';
import { readNavigation } from '../../../shell/navigation.js';
import { FORMAT_LOCALE } from '../../../platform/i18n/index.js';
import { track } from '../../../telemetry/beacon.js';
import { registry } from '../registry.js';
import { reportRoadmapFailure } from '../reportFailure.js';
import { appTarget } from '../routes.js';
import { t } from '../i18n/index.js';
import { RoadmapNames, keptChanges } from './KeptChanges.js';
import './kept.css';

// The list stands on the document's body, over the whole window, so it follows the window's width.
const WIDE = '(min-width: 1024px)';
const CLIPBOARD_REFUSALS = new Set(['NotAllowedError', 'SecurityError']);

const REASONS = {
  roadmapDeleted: t('roadmap.kept.reason.roadmapDeleted'),
  capFilled: t('roadmap.kept.reason.capFilled'),
  accessEnded: t('roadmap.kept.reason.accessEnded'),
  noteTooLong: t('roadmap.kept.reason.noteTooLong'),
};

// Each reason's icon (🧩 Kept · Row).
const ICONS = { roadmapDeleted: Trash2, accessEnded: Lock, capFilled: Pencil, noteTooLong: Pencil };

// The changes the list shows: those with words of their own.
export function listed(kept) {
  return kept.filter((change) => change.worded);
}

const formatted = (count) => new Intl.NumberFormat(FORMAT_LOCALE).format(count);

function useWide() {
  const subscribe = useCallback((changed) => {
    const query = window.matchMedia(WIDE);
    query.addEventListener('change', changed);
    return () => query.removeEventListener('change', changed);
  }, []);
  return useSyncExternalStore(subscribe, () => window.matchMedia(WIDE).matches, () => true);
}

// The names the device holds of what each listed roadmap holds, and of the room's roadmap, read from their tree scopes
// while the list is open.
function useRoadmapNames(engine, notices, room) {
  const roadmaps = [...new Set([...notices.map((notice) => RoadmapNames.roadmapOf(notice.scope)), room].filter(Boolean))].sort();
  const [names, setNames] = useState(RoadmapNames.NONE);
  useEffect(() => {
    const holds = roadmaps.map((roadmap) => engine.observe(`tree/${roadmap}`));
    const read = () => setNames(RoadmapNames.read(holds.map((hold, index) => [roadmaps[index], hold.getSnapshot().drawn])));
    const stops = holds.map((hold) => hold.subscribe(read));
    read();
    return () => {
      stops.forEach((stop) => stop());
      holds.forEach((hold) => hold.release());
    };
  }, [engine, roadmaps.join('\n')]);
  return names;
}

export function KeptList({ engine, notices, onClose }) {
  const { resolved: theme } = useAppearance();
  const wide = useWide();
  const room = appTarget(readNavigation().hash ?? '').treeId;
  const names = useRoadmapNames(engine, notices, room);
  const items = useMemo(() => listed(keptChanges(notices, registry, names).kept), [notices, names]);
  const [chosen, setChosen] = useState(null);
  const [askedAbout, setAskedAbout] = useState(null);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(null);
  const layer = useRef(null);
  const words = useRef(null);
  const opener = useRef(typeof document === 'undefined' ? null : document.activeElement);
  const focusNext = useRef({ title: true });
  const copies = useRef(0);
  const held = useRef(items.length > 0);
  const titleId = useId();
  const item = items.find((each) => each.id === chosen) ?? (wide ? items[0] ?? null : null);
  const page = item && !wide ? 'item' : 'list';
  const copy = copied !== null && copied.id === item?.id ? copied.outcome : null;
  // Discard asks about the item it was pressed on: one that leaves the list meanwhile takes its question with it.
  const asking = askedAbout !== null && askedAbout === item?.id;
  const count = t('roadmap.kept.count', { count: items.length, shown: formatted(items.length) });
  const roomTitle = room ? names.of(`tree/${room}`, { t: 'meta', id: 'meta' }) : '';

  useEffect(() => {
    if (items.length > 0) held.current = true;
    else if (held.current) onClose();
  }, [items.length]);
  useEffect(() => { if (askedAbout !== null && askedAbout !== item?.id) setAskedAbout(null); }, [askedAbout, item?.id]);
  useEffect(() => () => { if (opener.current?.isConnected) opener.current.focus({ preventScroll: true }); }, []);
  // Each page takes focus on its title; Back hands it to the row that opened the item, a question to Keep, and Keep back
  // to Discard.
  useLayoutEffect(() => {
    const next = focusNext.current;
    focusNext.current = { title: true };
    const target = next.row !== undefined ? [...layer.current.querySelectorAll('[data-kept-row]')].find((row) => row.dataset.keptRow === next.row)
      : next.discard ? layer.current.querySelector('.st-kept-discard button') : next.title ? layer.current.querySelector('h2') : null;
    target?.focus({ preventScroll: true });
  }, [page, wide]);
  useLayoutEffect(() => {
    if (asking) layer.current.querySelector('.st-kept-ask-keep button')?.focus({ preventScroll: true });
  }, [asking]);

  const choose = (id) => {
    copies.current += 1;
    setCopied(null);
    setAskedAbout(null);
    setChosen(id);
  };
  const back = () => {
    focusNext.current = { row: item?.id };
    choose(null);
  };
  const keep = () => {
    focusNext.current = { discard: true };
    setAskedAbout(null);
  };
  const copyText = async () => {
    const attempt = ++copies.current;
    const shown = item;
    try {
      await navigator.clipboard.writeText(shown.text);
      track('roadmap_kept', { step: 'copy', reason: shown.reason, outcome: 'copied' });
      if (copies.current === attempt) setCopied({ id: shown.id, outcome: 'copied' });
    } catch (error) {
      if (navigator.clipboard && !CLIPBOARD_REFUSALS.has(error?.name)) reportRoadmapFailure('roadmap-kept-copy', error);
      track('roadmap_kept', { step: 'copy', reason: shown.reason, outcome: 'failed' });
      if (copies.current === attempt) setCopied({ id: shown.id, outcome: 'failed' });
    }
  };
  const selectText = () => {
    window.getSelection()?.selectAllChildren(words.current);
    words.current.focus({ preventScroll: true });
    track('roadmap_kept', { step: 'select', reason: item.reason });
  };
  // A change whose notice the engine no longer holds, discarded in another tab, closes quietly.
  const discard = async () => {
    const shown = item;
    setBusy(true);
    try {
      const gone = await engine.dismissNotices([shown.id]) !== false;
      if (gone) track('roadmap_kept', { step: 'discard', reason: shown.reason });
    } catch (error) {
      reportRoadmapFailure('roadmap-kept-discard', error);
      setBusy(false);
      keep();
      return;
    }
    setBusy(false);
    choose(null);
  };
  const onKeyDown = (event) => {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      if (asking) keep();
      else if (page === 'item') back();
      else onClose();
      return;
    }
    wrapTab(event, layer.current);
  };

  const rows = (
    <ul className="st-kept-rows">
      {items.map((each) => {
        const Icon = ICONS[each.reason];
        return (
          <li key={each.id}>
            <button type="button" className="st-kept-row" aria-current={wide && each.id === item?.id ? 'true' : undefined}
              data-kept-row={each.id} onClick={() => { focusNext.current = { title: !wide }; choose(each.id); }}>
              <Icon className="st-kept-row-icon" size={16} aria-hidden="true" />
              <span className="st-kept-row-words">
                <span className="st-kept-row-title">{each.title}</span>
                <span className="st-kept-row-summary">{REASONS[each.reason]}</span>
              </span>
              <ChevronRight className="st-kept-row-mark" size={16} aria-hidden="true" />
            </button>
          </li>
        );
      })}
    </ul>
  );
  const Icon = item && ICONS[item.reason];
  const detail = item && (
    <p className="st-kept-detail" role="status">
      {!wide && <Icon className="st-kept-detail-icon" size={16} aria-hidden="true" />}
      <span>{copy === 'failed' ? t('roadmap.kept.copyFailed') : REASONS[item.reason]}</span>
    </p>
  );
  const wordsBlock = item && (
    <p ref={words} className="st-kept-words" tabIndex={-1}>{item.text}</p>
  );
  const question = item && (
    <div className={wide ? 'st-kept-ask' : 'st-kept-ask st-kept-ask--sheet'} role="alertdialog" aria-modal={wide ? undefined : 'true'}
      aria-labelledby={`${titleId}-ask`} aria-describedby={`${titleId}-ask-body`}>
      <p id={`${titleId}-ask`} className="st-kept-ask-title">{t('roadmap.kept.discardTitle')}</p>
      <p id={`${titleId}-ask-body`} className="st-kept-ask-body">{t('roadmap.kept.discardBody')}</p>
      <div className="st-kept-ask-verbs">
        <span className="st-kept-ask-keep"><Button variant="secondary" size={wide ? 'sm' : 'lg'} full={!wide} onClick={keep}>{t('roadmap.kept.keep')}</Button></span>
        <Button variant="danger" size={wide ? 'sm' : 'lg'} disabled={busy} onClick={discard}>{t('roadmap.kept.discard')}</Button>
      </div>
    </div>
  );
  const size = wide ? 'sm' : 'lg';
  const copyButton = copy === 'failed'
    ? <Button variant="secondary" size={size} full={!wide} onClick={selectText}>{t('roadmap.kept.selectText')}</Button>
    : <Button variant="secondary" size={size} full={!wide} onClick={copyText}>{copy === 'copied' ? t('roadmap.kept.copied') : t('roadmap.kept.copy')}</Button>;
  const discardButton = (
    <span className="st-kept-discard">
      <Button variant="ghost" size={size} onClick={() => setAskedAbout(item.id)}>{t('roadmap.kept.discard')}</Button>
      {wide && asking && question}
    </span>
  );

  const surface = wide ? (
    <section className="st-kept-dialog" role="dialog" aria-modal="true" aria-labelledby={titleId}>
      <header className="st-kept-head">
        <h2 id={titleId} tabIndex={-1}>{t('roadmap.kept.name')}</h2>
        {items.length > 0 && <span className="st-kept-count">{count}</span>}
        <button type="button" className="st-kept-close" aria-label={t('roadmap.common.close')} onClick={onClose}><X size={16} aria-hidden="true" /></button>
      </header>
      {items.length === 0 ? <p className="st-kept-empty">{t('roadmap.kept.empty')}</p> : (
        <>
          <p className="st-kept-lede">{t('roadmap.kept.lede')}</p>
          <div className="st-kept-split">
            {rows}
            {item && (
              <article className="st-kept-item">
                <h3 className="st-kept-item-title">{item.title}</h3>
                {detail}
                {wordsBlock}
                <div className="st-kept-actions">{discardButton}{copyButton}</div>
              </article>
            )}
          </div>
        </>
      )}
    </section>
  ) : (
    <section className="st-kept-page" role="dialog" aria-modal="true" aria-labelledby={titleId}>
      <nav className="st-kept-bar">
        {page === 'item'
          ? <button type="button" className="st-kept-back" onClick={back}><ArrowLeft size={16} aria-hidden="true" /><span>{count}</span></button>
          : <button type="button" className="st-kept-back" onClick={onClose}><ArrowLeft size={16} aria-hidden="true" /><span>{roomTitle || t('roadmap.common.back')}</span></button>}
      </nav>
      <div className="st-kept-page-body">
        {page === 'item' ? (
          <>
            <h2 id={titleId} tabIndex={-1}>{item.title}</h2>
            {detail}
            {wordsBlock}
          </>
        ) : (
          <>
            <h2 id={titleId} tabIndex={-1}>{t('roadmap.kept.name')}</h2>
            {items.length === 0 ? <p className="st-kept-empty">{t('roadmap.kept.empty')}</p> : (
              <>
                <p className="st-kept-count">{count}</p>
                <p className="st-kept-lede">{t('roadmap.kept.lede')}</p>
                {rows}
              </>
            )}
          </>
        )}
      </div>
      {page === 'item' && (
        <div className="st-kept-band">
          {discardButton}
          <span className="st-kept-band-copy">{copyButton}</span>
        </div>
      )}
      {page === 'item' && asking && (
        <>
          <div className="st-kept-sheet-scrim" onClick={keep} />
          {question}
        </>
      )}
    </section>
  );

  return createPortal(
    <div ref={layer} className={`st-kept ${wide ? 'st-kept--wide' : 'st-kept--narrow'}`} data-brand="roadmap" data-theme={theme} onKeyDown={onKeyDown}>
      {wide && <div className="st-kept-scrim" onClick={onClose} />}
      {surface}
    </div>,
    document.body,
  );
}
