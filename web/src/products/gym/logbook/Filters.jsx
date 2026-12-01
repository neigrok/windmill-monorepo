import React, { useEffect, useId, useRef, useState } from 'react';
import { Check, ChevronDown, ChevronLeft, ChevronRight, ChevronUp, PersonStanding, Search, X } from 'lucide-react';
import { t } from '../i18n/index.js';
import { monthLabel, MONTHS_SHORT } from './history.js';

// The log's filters, each a control that opens its list: a column head (`<button aria-haspopup="dialog">`) at 760 and wider,
// whose list is a non-modal dialog under it; below 760 a chip, whose list is a bottom sheet (`showModal`). `value` is what
// the control reads while its filter is set, `onClear` takes it off, and `list(close)` draws the list.
export function FilterControl({ kind, label, value = null, narrow = false, onClear = null, list }) {
  const [open, setOpen] = useState(false);
  const opener = useRef(null);
  const close = (returnFocus = true) => {
    setOpen(false);
    if (returnFocus) opener.current?.focus();
  };
  const toggle = () => setOpen((shown) => !shown);
  const Chevron = open ? ChevronUp : ChevronDown;
  return (
    <div className={`gym-filter is-${kind}${value ? ' is-active' : ''}${narrow ? ' is-chip' : ''}`}>
      <button ref={opener} type="button" className="gym-filter-open" aria-haspopup="dialog" aria-expanded={open} onClick={toggle}
        aria-label={value ? t('gym.logbook.filterSet', { filter: label, value }) : label}>
        {value && !narrow && <span className="gym-filter-dot" aria-hidden="true" />}
        <span className="gym-filter-label">{value ?? label}</span>
        {!narrow && <Chevron size={14} aria-hidden="true" />}
      </button>
      {value && narrow && onClear && <button type="button" className="gym-filter-clear" aria-label={t('gym.logbook.clearFilter', { filter: label })}
        onClick={onClear}><X size={12} aria-hidden="true" /></button>}
      {open && <FilterLayer label={label} narrow={narrow} onClose={close} around={opener}>{list(close)}</FilterLayer>}
    </div>
  );
}

// The layer a list opens in: under its head and non-modal on a wide page, a bottom sheet over the log on a narrow one. Escape
// and a press outside close it, and focus goes back to the control that opened it.
function FilterLayer({ label, narrow, onClose, around, children }) {
  const layer = useRef(null);
  useEffect(() => {
    const dialog = layer.current;
    if (narrow && dialog?.showModal) dialog.showModal();
    else if (dialog?.show) dialog.show();
    else dialog?.setAttribute('open', '');
    const away = (event) => {
      if (!dialog?.contains(event.target) && !around.current?.contains(event.target)) onClose(false);
    };
    document.addEventListener('pointerdown', away);
    return () => { document.removeEventListener('pointerdown', away); if (dialog?.open) dialog.close?.(); };
  }, []);
  return (
    <dialog ref={layer} className={`gym-filter-layer${narrow ? ' is-sheet' : ''}`} aria-label={label}
      onCancel={(event) => { event.preventDefault(); onClose(); }}
      onKeyDown={(event) => { if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); onClose(); } }}
      onClick={(event) => { if (narrow && event.target === layer.current) onClose(); }}>
      {children}
    </dialog>
  );
}

// One row of a list: what it picks, its count, a check when it is the filter set now.
function ListOption({ id, selected, active, count, countLabel, onPick, children }) {
  return (
    <li id={id} role="option" aria-selected={selected} className={`gym-filter-option${active ? ' is-active' : ''}${selected ? ' is-selected' : ''}`}
      onPointerDown={(event) => event.preventDefault()} onClick={onPick}>
      <span className="gym-filter-check" aria-hidden="true">{selected && <Check size={14} />}</span>
      <span className="gym-filter-name">{children}</span>
      {count != null && <span className="gym-filter-count" aria-label={countLabel}>{count}</span>}
    </li>
  );
}

// A listbox moved through with ↑ ↓ and picked with Enter, its active row named to the control that holds focus.
function useListKeys(count, pick) {
  const [active, setActive] = useState(-1);
  const onKeyDown = (event) => {
    if (event.key === 'ArrowDown') { event.preventDefault(); setActive((index) => Math.min(count - 1, index + 1)); }
    if (event.key === 'ArrowUp') { event.preventDefault(); setActive((index) => Math.max(0, index - 1)); }
    if (event.key === 'Enter' && active >= 0) { event.preventDefault(); pick(active); }
  };
  return { active, setActive, onKeyDown };
}

// Movement: a search over the movements in the current scope, most recently trained first, Bodyweight pinned above them
// when the log carries weigh-ins. Typing narrows the movements and sets the letters it matched in 500.
export function MovementList({ options, value, bodyweight = null, onPick }) {
  const [query, setQuery] = useState('');
  const base = useId();
  const typed = query.trim().toLowerCase();
  const shown = typed ? options.filter((option) => option.name.toLowerCase().includes(typed)) : options;
  const rows = [...(bodyweight ? [{ id: bodyweight.id, name: t('gym.bodyweight.title'), sessions: bodyweight.count, pinned: true }] : []), ...shown];
  const keys = useListKeys(rows.length, (index) => onPick(rows[index].id));
  useEffect(() => keys.setActive(-1), [typed]);
  const spelled = (name) => {
    const at = typed ? name.toLowerCase().indexOf(typed) : -1;
    if (at < 0) return name;
    return <>{name.slice(0, at)}<strong>{name.slice(at, at + typed.length)}</strong>{name.slice(at + typed.length)}</>;
  };
  return (
    <div className="gym-filter-list is-search">
      <label className="gym-filter-search">
        <Search size={16} aria-hidden="true" />
        <input type="search" autoFocus value={query} aria-label={t('gym.logbook.searchMovements')} aria-controls={`${base}-list`}
          aria-activedescendant={keys.active >= 0 ? `${base}-${keys.active}` : undefined}
          onChange={(event) => setQuery(event.target.value)} onKeyDown={keys.onKeyDown} />
        {typed && <span className="gym-filter-found">{t('gym.logbook.found', { shown: shown.length, of: options.length })}</span>}
      </label>
      <ul id={`${base}-list`} role="listbox" aria-label={t('gym.log.filterMovement')}>
        {rows.map((row, index) => <React.Fragment key={row.id}>
          <ListOption id={`${base}-${index}`} selected={value === row.id} active={keys.active === index} count={row.sessions}
            countLabel={row.pinned ? t('gym.logbook.weighInCount', { count: row.sessions }) : t('gym.logbook.workoutCount', { count: row.sessions })}
            onPick={() => onPick(row.id)}>
            {row.pinned && <PersonStanding size={16} aria-hidden="true" />}{row.pinned ? row.name : spelled(row.name)}
          </ListOption>
          {row.pinned && <li role="separator" className="gym-filter-divider" />}
        </React.Fragment>)}
      </ul>
    </div>
  );
}

// Routine: every routine of the current scope with its workouts, under All routines.
export function RoutineList({ options, value, total, onPick }) {
  const base = useId();
  const rows = [{ id: '', name: t('gym.logbook.allRoutines'), sessions: total }, ...options];
  const keys = useListKeys(rows.length, (index) => onPick(rows[index].id));
  const list = useRef(null);
  useEffect(() => { list.current?.focus(); }, []);
  return (
    <div className="gym-filter-list">
      <ul ref={list} tabIndex={0} id={`${base}-list`} role="listbox" aria-label={t('gym.log.filterRoutine')} onKeyDown={keys.onKeyDown}
        aria-activedescendant={keys.active >= 0 ? `${base}-${keys.active}` : undefined}>
        {rows.map((row, index) => <ListOption key={row.id || 'all'} id={`${base}-${index}`} selected={value === row.id} active={keys.active === index}
          count={row.sessions} countLabel={row.sessions == null ? undefined : t('gym.logbook.workoutCount', { count: row.sessions })} onPick={() => onPick(row.id)}>
          {row.name}
        </ListOption>)}
      </ul>
    </div>
  );
}

// Date: a year's months, each with its workouts, a month with none inert; the year steps between years that hold workouts.
// All dates and the whole year sit under the grid. `months` is `useHistoryDates`'s `[{ month: 'YYYY-MM', sessions }]`.
export function DateList({ months, year, month, failure = false, onRetry, onPick }) {
  const years = [...new Set(months.map((entry) => Number(entry.month.slice(0, 4))))].sort((a, b) => a - b);
  const [shown, setShown] = useState(year ?? years.at(-1) ?? null);
  const grid = useRef(null);
  const counts = new Map(months.map((entry) => [entry.month, entry.sessions]));
  const countOf = (value) => counts.get(`${shown}-${String(value).padStart(2, '0')}`) ?? 0;
  const total = months.reduce((sum, entry) => sum + entry.sessions, 0);
  const yearTotal = months.filter((entry) => Number(entry.month.slice(0, 4)) === shown).reduce((sum, entry) => sum + entry.sessions, 0);
  const at = years.indexOf(shown);
  useEffect(() => { grid.current?.querySelector('[tabindex="0"]')?.focus(); }, []);
  const roving = (event) => {
    const step = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -4, ArrowDown: 4 }[event.key];
    const cells = [...(grid.current?.querySelectorAll('button') ?? [])];
    const from = cells.indexOf(document.activeElement);
    if (!step || from < 0) return;
    event.preventDefault();
    for (let index = from + step; index >= 0 && index < cells.length; index += step) {
      if (!cells[index].disabled) { cells[index].focus(); return; }
    }
  };
  const focused = month && year === shown ? month : [...Array(12).keys()].map((index) => index + 1).find((value) => countOf(value) > 0);
  return (
    <div className="gym-filter-list is-dates">
      {failure && <p className="gym-filter-failed">{t('gym.logbook.datesFailed', { retry: <button type="button" onClick={onRetry}>{t('gym.common.retry')}</button> })}</p>}
      {shown !== null && <div className="gym-date-year">
        <button type="button" aria-label={t('gym.logbook.earlierYear')} disabled={at <= 0} onClick={() => setShown(years[at - 1])}><ChevronLeft size={16} aria-hidden="true" /></button>
        <span>{shown}</span>
        <button type="button" aria-label={t('gym.logbook.laterYear')} disabled={at < 0 || at >= years.length - 1} onClick={() => setShown(years[at + 1])}><ChevronRight size={16} aria-hidden="true" /></button>
      </div>}
      {shown !== null && <div ref={grid} role="grid" aria-label={String(shown)} className="gym-date-months" onKeyDown={roving}>
        {[0, 1, 2].map((row) => <div role="row" key={row}>
          {[1, 2, 3, 4].map((column) => {
            const value = row * 4 + column;
            const count = countOf(value);
            return <span role="gridcell" key={value}>
              <button type="button" disabled={count === 0} tabIndex={value === focused ? 0 : -1} aria-pressed={year === shown && month === value}
                aria-label={t('gym.logbook.monthWorkouts', { month: monthLabel(shown, value), count })}
                onClick={() => onPick({ year: shown, month: value })}>
                <span>{MONTHS_SHORT[value - 1]}</span><small>{count || '–'}</small>
              </button>
            </span>;
          })}
        </div>)}
      </div>}
      {!months.length && !failure && <p className="gym-filter-empty">{t('gym.logbook.noDates')}</p>}
      <ul role="listbox" aria-label={t('gym.logbook.jumpToDate')}>
        <ListOption selected={!year} count={total} countLabel={t('gym.logbook.workoutCount', { count: total })} onPick={() => onPick({ year: null, month: null })}>
          {t('gym.logbook.allDates')}
        </ListOption>
        {shown !== null && <ListOption selected={year === shown && !month} count={yearTotal} countLabel={t('gym.logbook.workoutCount', { count: yearTotal })}
          onPick={() => onPick({ year: shown, month: null })}>
          {t('gym.logbook.wholeYear', { year: shown })}
        </ListOption>}
      </ul>
    </div>
  );
}
