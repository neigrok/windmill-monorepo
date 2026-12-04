// §6 Kept on this browser (flows 49 and 56, boards 56.01–56.19). From 1024px it is a dialog over the room: the list,
// and beside it the item it has selected, with Discard, Copy and, for a sub-roadmap, Add back or Add as roadmap; Discard
// asks in a popover anchored to it. Below, it is a page under the shell head: the list with its count, a page for each
// item with its acts in a reach band at the thumb, and Discard asking in a bottom sheet. The list closes when its last
// item goes; opened with nothing in it (a stale toast), it says so. Its toasts (`KeptToast`) stand over the room.

import React, { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { createPortal } from 'react-dom';
import { ArrowLeft, ChevronRight, GitBranch, Lock, Pencil, Sparkle, Trash2, X } from 'lucide-react';
import { Button, Toast } from '../../../design-system';
import { wrapTab } from '../../../design-system/feedback/dialogFocus.js';
import { useAppearance } from '../../../shell/useAppearance.js';
import { readNavigation, requestNavigation } from '../../../shell/navigation.js';
import { FORMAT_LOCALE } from '../../../platform/i18n/index.js';
import { track } from '../../../telemetry/beacon.js';
import { AddAsRoadmap, AddBack, DiscardKept, DiscardKeptPart } from '../domain/carry.js';
import { reportRoadmapFailure } from '../reportFailure.js';
import { appTarget } from '../routes.js';
import { t } from '../i18n/index.js';
import { RoadmapNames, keptChanges } from './KeptChanges.js';
import './kept.css';

// The list stands on the document's body, over the whole window, so it follows the window's width.
const WIDE = '(min-width: 1024px)';
const CLIPBOARD_REFUSALS = new Set(['NotAllowedError', 'SecurityError']);
const TOAST_MS = 8000;

const REASONS = {
  roadmapDeleted: t('roadmap.kept.reason.roadmapDeleted'),
  capFilled: t('roadmap.kept.reason.capFilled'),
  accessEnded: t('roadmap.kept.reason.accessEnded'),
  noteTooLong: t('roadmap.kept.reason.noteTooLong'),
};

// Each item's kind icon (🧩 Kept · Row): a sub-roadmap, a Coach chat, edits, access ended, a roadmap deleted.
const ICONS = { subroadmap: GitBranch, coachChat: Sparkle, coach: Sparkle, edits: Pencil, roadmapDeleted: Trash2, accessEnded: Lock, capFilled: Pencil, noteTooLong: Pencil };

// The changes the list shows: those with words of their own, for a reason the boards give words to. A record the
// carry-over kept whole past its bound (pastBound) waits for its words (proposal 49.21).
export function listed(kept) {
  return kept.filter((change) => change.worded && Object.hasOwn(REASONS, change.reason));
}

const formatted = (count) => new Intl.NumberFormat(FORMAT_LOCALE).format(count);
const untitled = (title) => title || t('roadmap.common.untitled');

// Why a kept sub-roadmap goes back under its step, or what took the step from it, about the roadmap it was made under.
function placeLine(part) {
  const parent = untitled(part.about);
  if (part.row.why === 'roadmapGone') return part.about ? t('roadmap.kept.roadmapGone', { parent }) : t('roadmap.kept.roadmapGoneUnnamed');
  if (part.row.why === 'parentKept') return t('roadmap.kept.parentKept', { parent });
  if (part.row.why === 'stepTaken') return t('roadmap.kept.stepTaken', { parent });
  if (part.row.why === 'stepGone') return t('roadmap.kept.stepGone', { parent });
  if (part.row.why === 'depthLimit') return t('roadmap.kept.depthLimit', { parent });
  return t('roadmap.kept.madeUnder', { parent });
}

// One item of the list, a flow 49 change or a flow 56 part, as the list draws it: its icon, title, the line under it in
// the list, the line under it on its page, its words, the act that places it, its Discard's question and the label its
// events carry.
function itemOf(entry) {
  if (!('notice' in entry)) {
    return { id: entry.id, entry, icon: ICONS[entry.reason], title: entry.title, summary: REASONS[entry.reason], detail: REASONS[entry.reason],
      words: [{ name: '', text: entry.text }], text: entry.text, act: null, reason: entry.reason,
      ask: { title: t('roadmap.kept.discardTitle'), body: t('roadmap.kept.discardBody') } };
  }
  const shown = formatted(entry.count);
  const part = { id: entry.id, entry, icon: ICONS[entry.kind], words: entry.words, text: entry.text, act: null,
    ask: { title: t('roadmap.kept.discardPartTitle', { title: untitled(entry.title) }), body: t('roadmap.kept.discardPartBody') } };
  if (entry.kind === 'subroadmap') {
    return { ...part, title: untitled(entry.title), summary: t('roadmap.kept.row.subroadmap', { count: entry.count, shown }), detail: placeLine(entry),
      act: entry.row.act, reason: 'subtree', ask: { ...part.ask, body: entry.chat
        ? t('roadmap.kept.discardSubroadmapChatBody', { count: entry.count, shown }) : t('roadmap.kept.discardSubroadmapBody', { count: entry.count, shown }) } };
  }
  if (entry.kind === 'coachChat') {
    return { ...part, title: entry.title || t('roadmap.kept.chatUntitled'), summary: t('roadmap.kept.row.coachChat', { count: entry.count, shown }),
      detail: entry.about ? t('roadmap.kept.chatAbout', { roadmap: entry.about }) : t('roadmap.kept.chatAboutUnnamed'), reason: 'coachOther',
      ask: { ...part.ask, title: t('roadmap.kept.discardChatTitle') } };
  }
  if (entry.kind === 'coach') {
    return { ...part, title: entry.title || t('roadmap.kept.chatUntitled'), summary: t('roadmap.kept.row.coachChat', { count: entry.count, shown }),
      detail: t('roadmap.kept.coachNotAdded', { roadmap: untitled(entry.about) }), reason: 'notApplied', ask: { ...part.ask, title: t('roadmap.kept.discardChatTitle') } };
  }
  return { ...part, title: untitled(entry.title), summary: t('roadmap.kept.row.edits', { count: entry.count, shown }), detail: t('roadmap.kept.notApplied'),
    reason: 'notApplied', ask: { ...part.ask, title: t('roadmap.kept.discardEditsTitle') } };
}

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

// An act of the list's: its outcome, a refusal thrown as a failure.
async function runKept(runner, act) {
  const outcome = await runner.runAct(act);
  if (outcome.kind === 'refused') throw new Error('A kept act was refused');
  return outcome;
}

export function KeptList({ engine, runner, notices, carried = [], parts = [], at = null, onClose, onToast = () => {} }) {
  const { resolved: theme } = useAppearance();
  const wide = useWide();
  const room = appTarget(readNavigation().hash ?? '').treeId;
  const names = useRoadmapNames(engine, notices, room);
  const items = useMemo(() => [...parts, ...listed(keptChanges(notices, engine.registry, names, carried).kept)].map(itemOf),
    [notices, engine, names, carried, parts]);
  const [chosen, setChosen] = useState(at);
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
  // What follows an act that committed, the work already landed: the act let go, the engine keeping no Undo of it, and
  // a part's notice dismissed once its ledger says nothing of it is left. A failure here is its own report.
  const settle = async (outcome, entry) => {
    try {
      await runner.release(outcome.receipt.gestureId);
      if ('notice' in entry && outcome.result.left === 0) await engine.dismissNotice(entry.notice.id);
    } catch (error) {
      reportRoadmapFailure('roadmap-kept-settle', error);
    }
  };
  // A change's notice the engine no longer holds, a record the ledger no longer keeps, or a part its notice no longer
  // holds, each discarded in another tab, closes quietly.
  const discard = async () => {
    const shown = item;
    setBusy(true);
    let committed = null;
    try {
      if ('notice' in shown.entry) committed = await runKept(runner, new DiscardKeptPart(shown.entry.notice, shown.entry.row.id));
      else if (shown.entry.carriedFrom !== null) committed = await runKept(runner, new DiscardKept(shown.entry.carriedFrom, shown.entry.ledgerId));
      const gone = committed === null ? (await engine.dismissNotice(shown.id)) !== false : committed.kind === 'committed';
      if (gone) track('roadmap_kept', { step: 'discard', reason: shown.reason });
    } catch (error) {
      reportRoadmapFailure('roadmap-kept-discard', error);
      setBusy(false);
      keep();
      return;
    }
    setBusy(false);
    choose(null);
    if (committed?.kind === 'committed') await settle(committed, shown.entry);
  };
  // Add back, or Add as roadmap where its step is no longer its own: the sub-roadmap placed in one act, said by a toast
  // whose Open opens it. One the act cannot place any more (another tab placed it, or took its step) places nothing, and the
// list reads it as it now stands.
  const place = async () => {
    const shown = item;
    const act = shown.act;
    setBusy(true);
    let outcome;
    try {
      outcome = await runKept(runner, act === 'addBack' ? new AddBack(shown.entry.notice, shown.entry.row.id) : new AddAsRoadmap(shown.entry.notice, shown.entry.row.id));
    } catch (error) {
      reportRoadmapFailure('roadmap-kept-place', error, { act });
      setBusy(false);
      return;
    }
    setBusy(false);
    if (outcome.kind !== 'committed') {
      track('roadmap_kept', { step: act, reason: shown.reason, outcome: outcome.result.why });
      return;
    }
    track('roadmap_kept', { step: act, reason: shown.reason, outcome: 'placed' });
    choose(null);
    const title = untitled(shown.entry.title);
    onToast({ key: `placed:${outcome.result.tree}`, tone: 'success', action: 'open', tree: outcome.result.tree,
      message: act === 'addBack' ? t('roadmap.kept.addedBack', { title, roadmap: untitled(shown.entry.about) }) : t('roadmap.kept.addedAsRoadmap', { title }) });
    await settle(outcome, shown.entry);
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
        const Icon = each.icon;
        return (
          <li key={each.id}>
            <button type="button" className="st-kept-row" aria-current={wide && each.id === item?.id ? 'true' : undefined}
              data-kept-row={each.id} onClick={() => { focusNext.current = { title: !wide }; choose(each.id); }}>
              <Icon className="st-kept-row-icon" size={16} aria-hidden="true" />
              <span className="st-kept-row-words">
                <span className="st-kept-row-title">{each.title}</span>
                <span className="st-kept-row-summary">{each.summary}</span>
              </span>
              <ChevronRight className="st-kept-row-mark" size={16} aria-hidden="true" />
            </button>
          </li>
        );
      })}
    </ul>
  );
  const Icon = item?.icon;
  const detail = item && (
    <p className="st-kept-detail" role="status">
      {!wide && <Icon className="st-kept-detail-icon" size={16} aria-hidden="true" />}
      <span>{copy === 'failed' ? t('roadmap.kept.copyFailed') : item.detail}</span>
    </p>
  );
  const wordsBlock = item && (
    <div ref={words} className="st-kept-words" tabIndex={-1}>
      {item.words.map((each, index) => (
        <div key={index} className="st-kept-word">
          {each.name && <span className="st-kept-word-name">{each.name}</span>}
          {each.text && <span className="st-kept-word-text">{each.text}</span>}
        </div>
      ))}
    </div>
  );
  const question = item && (
    <div className={wide ? 'st-kept-ask' : 'st-kept-ask st-kept-ask--sheet'} role="alertdialog" aria-modal={wide ? undefined : 'true'}
      aria-labelledby={`${titleId}-ask`} aria-describedby={`${titleId}-ask-body`}>
      <p id={`${titleId}-ask`} className="st-kept-ask-title">{item.ask.title}</p>
      <p id={`${titleId}-ask-body`} className="st-kept-ask-body">{item.ask.body}</p>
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
      <Button variant="ghost" size={size} onClick={() => { onToast(null); setAskedAbout(item.id); }}>{t('roadmap.kept.discard')}</Button>
      {wide && asking && question}
    </span>
  );
  const placeButton = item?.act && (
    <button type="button" className="st-kept-place" disabled={busy} onClick={place}>
      {item.act === 'addBack' ? t('roadmap.kept.addBack') : t('roadmap.kept.addAsRoadmap')}
    </button>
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
                <div className="st-kept-actions">{discardButton}{copyButton}{placeButton}</div>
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
          <div className="st-kept-band-row">{discardButton}<span className="st-kept-band-copy">{copyButton}</span></div>
          {placeButton}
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

// A toast of the list's over the room (56.05, 56.12, 56.14, 56.15, 56.19): what a sign-in left on this browser, with
// View, or what an act placed, with Open, which closes the list and opens what it placed (`onOpen`). It goes by itself
// after a while, or by its ×.
export function KeptToast({ toast, listOpen, onView, onOpen, onClose }) {
  const { resolved: theme } = useAppearance();
  const wide = useWide();
  useEffect(() => {
    const timer = setTimeout(onClose, TOAST_MS);
    return () => clearTimeout(timer);
  }, [toast.key]);
  const open = () => {
    track('roadmap_kept', { step: 'open-placed' });
    onOpen();
    requestNavigation({ key: `kept:open:${toast.tree}`, run: (tx) => tx.navigate(`#/app/${toast.tree}`) });
  };
  const action = toast.action === 'view' ? { label: t('roadmap.kept.view'), onClick: () => onView(toast.at) } : { label: t('roadmap.kept.open'), onClick: open };
  return createPortal(
    <div className={`st-kept-toast${wide ? '' : ' st-kept-toast--narrow'}${listOpen ? ' is-over-list' : ''}`} data-brand="roadmap" data-theme={theme} role="status">
      <Toast tone={toast.tone} action={action} onClose={onClose}>{toast.message}</Toast>
    </div>,
    document.body,
  );
}
