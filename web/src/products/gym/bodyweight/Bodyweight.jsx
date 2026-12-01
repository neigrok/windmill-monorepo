import React, { useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Calendar, ChevronDown } from 'lucide-react';
import { Button, DotChart, Sheet, Tabs } from '../../../design-system/index.js';
import { Reader, Views } from '../../../platform/domain-kit/reading.js';
import { useAppearance } from '../../../shell/useAppearance.js';

import { DateButton } from '../DateButton.jsx';
import { t } from '../i18n/index.js';
import { dayLabel } from '../log.js';
import { unitSymbol, weightUnit } from '../units.js';
import { useDomainRead } from '../useDomainRead.js';
import { Bodyweight } from '../domain/bodyweight.js';
import { bodyweightDocument, gymMoment, gymStep, preferencesDocument, weighInInput, weighInKilograms, useGymApi } from '../gymRuntime.js';
import { capitalized } from '../../../platform/i18n/index.js';
import {
  axisDate, axisValue, BODYWEIGHT_TITLE, chartCaption, chartDomainOf, chartPointsOf,
  DEFAULT_WINDOW, deleteRefusal, DELETE_VERB, FAILED,
  fieldValueOf, gapLabel, msOfDateLocal,
  NO_WEIGH_INS_IN_WINDOW, OPENING, readingLine, SAVE_VERB, saveRefusal,
  WEIGH_IN_VERB, WINDOWS,
} from './bodyweight.js';

export function useBodyweight(log) {
  const api = useGymApi();
  const hidden = log.hidden('bodyweight');
  const view = useDomainRead((read) => {
    // The room hides a requested delete before storage can publish the engine's held view.
    if (hidden.size > 0) read = new Reader(new Views(read.registry, { ...read.views,
      drawn: new Map([...read.views.drawn].filter(([, row]) => row.t !== 'weighin' || !hidden.has(row.id))),
    }), read.scope, read.moment);
    const weights = new Bodyweight(read);
    return { weights, unit: preferencesDocument(read).units, ...bodyweightDocument(read, {}, weights) };
  }, [JSON.stringify([...hidden].sort())]);
  const save = async (write) => {
    try { await api.saveBodyweight(write.dateLocal, write); return null; }
    catch (error) { return saveRefusal(error); }
  };
  const remove = (dateLocal) => log.holdDelete({
    kind: 'bodyweight', id: dateLocal, refused: (error) => log.say(deleteRefusal(error)),
  });
  return { phase: view.data?.weights.stance === 'unknown' ? 'loading' : view.phase,
    weights: view.data?.weights, unit: view.data?.unit ?? 'kg', rows: view.data?.entries ?? [], latest: view.data?.latest ?? null,
    retry: view.retry, save, remove };
}

// Weigh in and Fix weigh-in (WL.15, WL.16): the weight in the account's unit, typed into a field as wide as its value, and the
// day it was on — today, or an earlier day the picker chooses; a weigh-in being fixed keeps its own. From 760 it is a
// non-modal popover under its `opener`, drawn on the page itself so no room's frame offsets or clips it; under 760
// (`narrow`) a short sheet with Cancel and Save in its head. Enter saves, Escape and Cancel close and hand focus back to the
// opener. A day the domain refuses is said in its words: the forms leave validation to it. `onSave` and `onDelete` answer
// null when the write landed and the refusal to draw when it did not.
export function WeighIn({ entry = null, fixedDate = null, opener = null, narrow = false, onSave, onDelete = null, onClose, now = Date.now(), unit = weightUnit() }) {
  const [field, setField] = useState(() => ({ text: entry ? fieldValueOf(entry.weightKg, unit) : '', unit }));
  const parsed = weighInKilograms(field.text, field.unit);
  const text = field.unit === unit || parsed.refusal ? field.text : fieldValueOf(parsed.weightKg, unit);
  const today = gymMoment(now).today.text;
  const [date, setDate] = useState(() => fixedDate ?? entry?.dateLocal ?? today);
  const [refusal, setRefusal] = useState('');
  const [busy, setBusy] = useState(false);
  const popover = useRef(null);
  const { resolved: theme } = useAppearance();
  const title = fixedDate ? t('gym.logbook.fixWeighIn') : WEIGH_IN_VERB;
  const close = ({ refocus = true } = {}) => {
    onClose();
    if (refocus && opener?.isConnected) opener.focus();
  };

  // The popover stands under its opener, inside the page's edges, and follows it as the page scrolls — but never past the
  // edges of the view its opener scrolls in, so what is being typed stays in sight while the opener scrolls away. An opener
  // the page redraws leaves it where it stood (a navigation closes it in the log). A press anywhere else lets it go, and so
  // does Escape, wherever focus has gone.
  useLayoutEffect(() => {
    const dialog = popover.current;
    if (narrow || !dialog) return undefined;
    if (typeof dialog.showPopover === 'function') dialog.showPopover();
    else if (typeof dialog.show === 'function') dialog.show();
    const place = () => {
      // With no opener to hang from, the popover stands where a dialog would, in the middle of the page.
      if (!opener) { dialog.style.inset = '0'; dialog.style.margin = 'auto'; return; }
      if (!opener.isConnected) return;
      const at = opener.getBoundingClientRect();
      const view = opener.closest('.gym-scroll')?.getBoundingClientRect() ?? { top: 0, bottom: window.innerHeight };
      const top = Math.min(Math.max(at.bottom + 8, view.top + 8), view.bottom - dialog.offsetHeight - 8);
      dialog.style.top = `${Math.max(top, view.top + 8)}px`;
      dialog.style.left = `${Math.max(16, Math.min(at.left, window.innerWidth - dialog.offsetWidth - 16))}px`;
    };
    const away = (event) => {
      if (!dialog.contains(event.target) && !opener?.contains(event.target)) close({ refocus: false });
    };
    const escape = (event) => { if (event.key === 'Escape') { event.preventDefault(); close(); } };
    place();
    window.addEventListener('resize', place);
    document.addEventListener('scroll', place, true);
    document.addEventListener('pointerdown', away);
    document.addEventListener('keydown', escape);
    return () => {
      window.removeEventListener('resize', place);
      document.removeEventListener('scroll', place, true);
      document.removeEventListener('pointerdown', away);
      document.removeEventListener('keydown', escape);
      if (dialog.matches?.(':popover-open')) dialog.hidePopover();
      else if (dialog.open) dialog.close();
    };
  }, [narrow, opener]);

  const save = async (event) => {
    event?.preventDefault();
    if (busy) return;
    // A setting change only respells the input; saving keeps the amount the person typed.
    const write = weighInInput(field.text, date, undefined, field.unit);
    if (write.refusal) {
      gymStep('bodyweight-save', 'refused', 'domain');
      setRefusal(write.refusal);
      return;
    }
    setBusy(true);
    const refused = await onSave(write);
    if (refused) {
      setRefusal(refused);
      setBusy(false);
      return;
    }
    if (opener?.isConnected) opener.focus();
  };
  // One press. The window holds the delete, the weigh-in closes in the same act, and the room's transient is where the way
  // back is drawn.
  const remove = () => onDelete(fixedDate);

  const shownDay = date === today ? t('gym.common.today') : dayLabel(msOfDateLocal(date));
  const body = <>
    <span className="gym-weigh-weight">
      <input
        className="gym-weigh-input"
        type="text"
        inputMode="decimal"
        autoComplete="off"
        value={text}
        style={{ '--gym-weigh-chars': Math.max(text.length, 3) }}
        aria-label={t('gym.bodyweight.field', { unit })}
        aria-invalid={Boolean(refusal)}
        aria-describedby={refusal ? 'gym-weigh-refusal' : undefined}
        onChange={(event) => { setField({ text: event.target.value, unit }); setRefusal(''); }}
        autoFocus
      />
      <span className="gym-weigh-unit" aria-hidden="true">{unitSymbol(unit)}</span>
    </span>
    {fixedDate
      ? <span className="gym-weigh-day"><Calendar size={16} aria-hidden="true" />{dayLabel(msOfDateLocal(fixedDate))}</span>
      : <DateButton className="gym-weigh-day" value={date} max={today} label={t('gym.bodyweight.dateOf', { day: shownDay })}
        onChange={(value) => { setDate(value); setRefusal(''); }}>
        <Calendar size={16} aria-hidden="true" /><span>{capitalized(shownDay)}</span><ChevronDown size={14} aria-hidden="true" />
      </DateButton>}
    {refusal && <p id="gym-weigh-refusal" className="gym-weigh-refusal" role="alert">{refusal}</p>}
  </>;

  if (narrow) {
    return (
      <Sheet label={title} onClose={close} className="gym-weigh is-sheet">
        <form noValidate onSubmit={save}>
          <header className="gym-sheet-bar">
            <button type="button" onClick={() => close()}>{t('gym.common.cancel')}</button>
            <span><strong>{title}</strong></span>
            <button type="submit" className="is-save" aria-busy={busy}>{SAVE_VERB}</button>
          </header>
          {body}
          {onDelete && <button type="button" className="gym-weigh-delete" onClick={remove}>{DELETE_VERB}</button>}
        </form>
      </Sheet>
    );
  }
  // On the page itself, outside every room's frame, it carries the room's skin and theme with it.
  const drawn = (
    <dialog ref={popover} popover="manual" className="gym-weigh is-popover gym-skin" data-brand="gym" data-theme={theme} aria-label={title}>
      <form noValidate onSubmit={save}>
        <p className="gym-weigh-title">{title}</p>
        {body}
        <footer className="gym-weigh-foot">
          {onDelete && <button type="button" className="gym-weigh-delete" onClick={remove}>{DELETE_VERB}</button>}
          <Button variant="ghost" size="sm" onClick={() => close()}>{t('gym.common.cancel')}</Button>
          <Button size="sm" type="submit" ariaBusy={busy}>{SAVE_VERB}</Button>
        </footer>
      </form>
    </dialog>
  );
  return typeof document !== 'undefined' && document.body ? createPortal(drawn, document.body) : drawn;
}

// The weight history's chart beside the log under its Bodyweight filter: a dot per weigh-in in a stated window, joined only
// within a week, the window's caption and the gap under it, and the latest reading. `compact` draws it as the one card a
// narrow page shows above the table. A dot opens its weigh-in through `onPick`, handed the day and the dot, which a press
// has just focused.
export function BodyweightChart({ weights, compact = false, onPick = null }) {
  const [windowId, setWindowId] = useState(DEFAULT_WINDOW);
  const chart = weights.weights?.chart(windowId === 'all' ? 'all' : 'recent');
  const shown = (chart?.dots ?? []).map((entry) => ({ dateLocal: entry.day.text, weightKg: entry.kg }));
  const reading = readingLine(weights.latest, Date.now(), weights.unit);
  const gaps = (chart?.gaps ?? []).map((gap) => gapLabel({ at: msOfDateLocal(gap.after.text) }, { at: msOfDateLocal(gap.before.text) }));
  const tabs = <Tabs tabs={WINDOWS.map((window) => ({ value: window.id, label: window.label }))} value={windowId} onChange={setWindowId} />;
  return (
    <section className={`gym-weight-chart${compact ? ' is-compact' : ''}`} aria-label={BODYWEIGHT_TITLE}>
      {compact ? <div className="gym-weight-chart-head">{reading && <p>{reading}</p>}{tabs}</div>
        : <><h2 className="gym-section-title">{BODYWEIGHT_TITLE}</h2>{tabs}</>}
      {weights.phase === 'loading' && <p className="gym-quiet">{OPENING}</p>}
      {weights.phase === 'failed' && <p className="gym-read-failed">{FAILED} <Button variant="secondary" size="sm" onClick={weights.retry}>{t('gym.common.retry')}</Button></p>}
      {weights.phase === 'ready' && weights.rows.length > 0 && shown.length === 0 && <p className="gym-quiet">{NO_WEIGH_INS_IN_WINDOW}</p>}
      {shown.length > 0 && <div className="gym-weight-chart-card">
        <DotChart
          points={chartPointsOf(shown, weights.unit)}
          domain={chartDomainOf(weights.weights, windowId)}
          joins={(from, to) => !chart.gaps.some((gap) => gap.after.text === from.dateLocal && gap.before.text === to.dateLocal)}
          gapLabel={gapLabel}
          formatValue={(value) => axisValue(value, weights.unit)}
          formatDate={axisDate}
          height={compact ? 110 : 160}
          compact={compact}
          ariaLabel={BODYWEIGHT_TITLE}
          onPick={onPick ? (point) => onPick(point.dateLocal, document.activeElement) : null}
        />
        <p className="gym-weight-chart-caption">{[chartCaption(windowId, shown.length), ...(compact ? gaps : [])].join(' · ')}</p>
        {!compact && gaps.map((gap) => <p className="gym-weight-chart-caption" key={gap}>{gap}</p>)}
      </div>}
      {!compact && reading && <p className="gym-weight-chart-reading">{reading}</p>}
    </section>
  );
}
