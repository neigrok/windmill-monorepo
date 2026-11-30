import React, { useEffect, useRef, useState } from 'react';
import { ClipboardList, Clock, MessageSquare, MoreHorizontal, Pencil, PersonStanding, Plus, Share2, TimerOff, Trash2, Weight, X } from 'lucide-react';
import { Button } from '../../../design-system/index.js';
import { readSetFields } from '../correction/correction.js';
import { t } from '../i18n/index.js';
import { CLOSED_ITSELF_NOTE, dayLabel, fmt, fmtKg, NO_ROUTINE, recordHref, timeLabel, tonnageLabel } from '../log.js';
import { gapLabel, msOfDateLocal, weightReading } from '../bodyweight/bodyweight.js';
import { estimateValue } from '../progress/progress.js';
import { weightUnit } from '../units.js';
import { monthLabel } from './history.js';
import './table.css';

const SETS_SHOWN = 5;
const DONE_MS = 600;
const OUTLINE_MS = 2000;
const HINT_KEY = 'windmill:gym:logCellHint';
const HINT_EDITS = 3;

// A weight as the log prints a body's: one decimal at least, the two the wire holds when it holds them.
const BODY = new Intl.NumberFormat('en-US', { minimumFractionDigits: 1, maximumFractionDigits: 2 });
function bodyReading(weightKg, unit = weightUnit()) {
  return BODY.format(Number(weightReading(weightKg, unit)));
}

// An estimate as the table states it: the account's unit, to a tenth.
function estimateReading(e1rm, unit = weightUnit()) {
  const shown = estimateValue(e1rm, unit);
  return shown === '—' ? shown : Number(shown).toFixed(1);
}

// A change signed with a real minus, no colour and no arrow.
function changeReading(changeKg, unit = weightUnit()) {
  if (changeKg === null) return '';
  return `${changeKg > 0 ? '+' : changeKg < 0 ? '−' : ''}${bodyReading(Math.abs(changeKg), unit)}`;
}

// One set as its cell prints it: `bw` at no load, a load added to the body with its plus, and the load the way every gym
// surface prints one otherwise.
export function cellLoad(weightKg, basis, unit = weightUnit()) {
  if (weightKg === 0) return t('gym.logbook.bodyweightShort');
  return `${basis === 'added' && weightKg > 0 ? '+' : ''}${fmt(weightKg, unit)}`;
}

const dayOf = (text) => dayLabel(msOfDateLocal(text));
// The day menu's acts, each drawn with its glyph.
const MENU_ICONS = { edit: Pencil, share: Share2, review: ClipboardList, discard: Trash2 };
const monthOf = (text) => text.slice(0, 7);

// The log's table (WL): a grid whose rows a band per day groups, filtered from its column heads. `bands` are logTable's;
// `view` is `days` (bands with a row per movement), `folded` (one row per day, the Movement filter) or `bodyweight`. `heads`
// holds the Date, Routine and Movement controls a wide page puts in the head row. `editor` holds the owner's writes and is
// null on a log that is only read, such as a shared one: no cell opens, no menu is drawn.
export function LogTable({ bands, view = 'days', heads = null, narrow = false, density = 'comfortable', unit = weightUnit(), foot = null,
  highlight = null, notice = null, editor = null, focusSet = null }) {
  const grid = useRef(null);
  const [editing, setEditing] = useState(null);
  const [done, setDone] = useState(null);
  const [outlined, setOutlined] = useState(null);
  // Where focus goes as an open cell closes: back to that set's cell, once the table draws it.
  const [focusAfter, setFocusAfter] = useState(null);
  useEffect(() => {
    if (!focusAfter) return;
    const button = grid.current?.querySelector(`[data-set="${CSS.escape(focusAfter)}"]`);
    if (button) { button.focus(); setFocusAfter(null); }
  }, [focusAfter, bands]);
  useEffect(() => {
    if (!highlight) return undefined;
    const band = grid.current?.querySelector(`[data-session="${CSS.escape(highlight)}"]`);
    if (!band) return undefined;
    band.scrollIntoView?.({ block: 'start' });
    if (focusSet) band.querySelector(`[data-set="${CSS.escape(focusSet)}"]`)?.focus();
    setOutlined(highlight);
    const timer = setTimeout(() => setOutlined(null), OUTLINE_MS);
    return () => clearTimeout(timer);
  }, [highlight, focusSet, Boolean(bands.find((band) => band.sessionId === highlight))]);
  useEffect(() => {
    if (!done) return undefined;
    const timer = setTimeout(() => setDone(null), DONE_MS);
    return () => clearTimeout(timer);
  }, [done]);
  const cells = { editor, narrow, unit, editing, setEditing, done, setDone, setFocusAfter, grid };
  const setHeads = view === 'bodyweight'
    ? [t('gym.logbook.weight'), t('gym.logbook.change'), t('gym.logbook.since')]
    : Array.from({ length: SETS_SHOWN }, (_, index) => String(index + 1));
  let month = null;
  const monthRow = (text, always) => {
    const changed = month !== monthOf(text);
    const first = month === null;
    month = monthOf(text);
    if (!changed || (first && !always)) return null;
    return <div role="row" className="gym-log-month" key={`month-${month}`}>
      <span role="rowheader">{monthLabel(Number(text.slice(0, 4)), Number(text.slice(5, 7)))}</span>
    </div>;
  };
  return (
    <div ref={grid} role="grid" aria-label={t('gym.logbook.tableLabel')} aria-readonly={!editor} aria-busy={foot?.state === 'loading'}
      className={`gym-log-table is-${view} is-${density}${narrow ? ' is-narrow' : ''}`}>
      <div role="rowgroup" className="gym-log-columns">
        <div role="row">
          {!narrow && <>
            <span role="columnheader" className="gym-col-date">{heads?.date ?? t('gym.logbook.date')}</span>
            <span role="columnheader" className="gym-col-routine">{heads?.routine ?? t('gym.log.filterRoutine')}</span>
            <span role="columnheader" className="gym-col-movement">{heads?.movement ?? t('gym.log.filterMovement')}</span>
          </>}
          {setHeads.map((label) => <span role="columnheader" className="gym-col-set" key={label}>{label}</span>)}
          {view !== 'bodyweight' && <span role="columnheader" className="gym-col-e1rm">{t('gym.progress.e1rm')}</span>}
        </div>
      </div>
      {notice && <div role="rowgroup"><div role="row" className="gym-log-notice"><span role="gridcell">{notice}</span></div></div>}
      {bands.map((band) => {
        const key = band.kind === 'gap' ? `gap-${band.to}` : band.sessionId ?? `weigh-${band.day}`;
        const month = band.kind === 'gap' ? null : monthRow(band.day, view !== 'days');
        return <React.Fragment key={key}>
          {month}
          {band.kind === 'workout' && view === 'days' && <DayBand band={band} outlined={outlined === band.sessionId} cells={cells} />}
          {band.kind === 'workout' && view === 'folded' && <FoldedDay band={band} outlined={outlined === band.sessionId} cells={cells} />}
          {band.kind === 'weigh-in' && view === 'days' && <WeighInBand band={band} editor={editor} unit={unit} />}
          {band.kind === 'weigh-in' && view === 'bodyweight' && <WeighInRow band={band} editor={editor} unit={unit} narrow={narrow} />}
          {band.kind === 'gap' && <div role="rowgroup"><div role="row" className="gym-log-gap">
            <span role="gridcell">{gapLabel({ at: msOfDateLocal(band.from) }, { at: msOfDateLocal(band.to) })}</span>
          </div></div>}
        </React.Fragment>;
      })}
      {foot && <TableFoot foot={foot} />}
    </div>
  );
}

// The day's band: date and routine, then each fact as icon and figure, and the day's menu.
function DayBand({ band, outlined, cells }) {
  const unit = cells.unit;
  const tonnage = tonnageLabel(band.tonnageKg, unit);
  return (
    <div role="rowgroup" className={`gym-day${outlined ? ' is-outlined' : ''}`} data-session={band.sessionId}>
      <div role="row" className="gym-day-band">
        <span role="rowheader" className="gym-col-date">{dayLabel(band.startedAt)}</span>
        <span role="gridcell" className="gym-col-routine">{band.routineName ?? NO_ROUTINE}</span>
        <span role="gridcell" className="gym-day-facts">
          {band.weighIn && <span className="gym-fact" aria-label={t('gym.logbook.weighedFact', { weight: bodyReading(band.weighIn.weightKg, unit), unit })}>
            <PersonStanding size={14} aria-hidden="true" /><span aria-hidden="true">{bodyReading(band.weighIn.weightKg, unit)}</span></span>}
          <span className="gym-fact"><Clock size={14} aria-hidden="true" />{timeLabel(band.startedAt)}–{timeLabel(band.finishedAt)}</span>
          <span className="gym-fact">{t('gym.log.rowSets', { count: band.workingSets })}</span>
          {tonnage && <span className="gym-fact" aria-label={t('gym.logbook.tonnageFact', { tonnage, unit })}>
            <Weight size={14} aria-hidden="true" /><span aria-hidden="true">{tonnage}</span></span>}
          {band.closedItself && <span className="gym-fact" title={CLOSED_ITSELF_NOTE} aria-label={CLOSED_ITSELF_NOTE}>
            <TimerOff size={14} aria-hidden="true" /></span>}
        </span>
        <span role="gridcell" className="gym-col-menu">{cells.editor && <DayMenu band={band} editor={cells.editor} />}</span>
      </div>
      {band.rows.map((row) => <MovementRow key={row.exerciseId} band={band} row={row} cells={cells} />)}
    </div>
  );
}

// A Movement filter folds each day into one row: its date and routine, the movement's reps and tonnage for the day.
function FoldedDay({ band, outlined, cells }) {
  const row = band.rows[0];
  if (!row) return null;
  const tonnage = tonnageLabel(row.tonnageKg, cells.unit);
  return (
    <div role="rowgroup" className={`gym-day is-folded${outlined ? ' is-outlined' : ''}`} data-session={band.sessionId}>
      <MovementRow band={band} row={row} cells={cells} lead={<>
        <span role="rowheader" className="gym-col-date">{dayLabel(band.startedAt)}</span>
        <span role="gridcell" className="gym-col-routine">{band.routineName ?? NO_ROUTINE}</span>
        <span role="gridcell" className="gym-col-movement gym-folded-totals">
          {tonnage ? t('gym.logbook.repsTonnage', { reps: row.reps, tonnage }) : t('gym.logbook.repsOnly', { reps: row.reps })}
        </span>
      </>} />
    </div>
  );
}

// A movement's row: its name opening its record, the basis its loads are read in, a cell per set — more than five run on
// under the first columns with their ordinals — and its estimate for the day, the movement's best in pr-ink with its dot.
function MovementRow({ band, row, cells, lead = null }) {
  const { editor, narrow, unit, editing } = cells;
  const name = row.name ?? t('gym.log.unknownMovement');
  const basis = row.basis === 'each' || (row.basis === 'added' && row.cells.some((cell) => cell.weightKg !== 0)) ? row.basis : null;
  const editable = Boolean(editor?.editable(band));
  const adding = editing?.sessionId === band.sessionId && editing.exerciseId === row.exerciseId && editing.setId === null;
  const last = row.cells.at(-1);
  return (
    <div role="row" className={`gym-move${editing?.sessionId === band.sessionId && editing.exerciseId === row.exerciseId ? ' is-editing' : ''}`}>
      {lead ?? <span role="rowheader" className="gym-col-movement gym-move-name">
        {editor ? <a href={recordHref(row.exerciseId, { screen: 'log', href: editor.from })}>{name}</a> : <span>{name}</span>}
        {basis && <small>{basis === 'each' ? t('gym.logbook.basisEach') : t('gym.logbook.basisAdded')}</small>}
      </span>}
      {lead && narrow && <span className="gym-move-name is-narrow-name"><span>{name}</span></span>}
      <span role="none" className="gym-move-sets" data-cells={`${band.sessionId}:${row.exerciseId}`}>
        {row.cells.map((cell, index) => <SetCell key={cell.setId} band={band} row={row} cell={cell} index={index} name={name} basis={row.basis} cells={cells} />)}
        {adding && <SetCell band={band} row={row} cell={{ setId: null, weightKg: last?.weightKg ?? 0, reps: last?.reps ?? 1, hasNote: false, same: false }}
          index={row.cells.length} name={name} basis={row.basis} cells={cells} />}
        {editable && !adding && !narrow && <span role="gridcell" className="gym-cell is-ghost">
          <button type="button" aria-label={t('gym.logbook.addSet', { movement: name })}
            onClick={() => cells.setEditing({ sessionId: band.sessionId, exerciseId: row.exerciseId, setId: null })}><Plus size={14} aria-hidden="true" /></button>
        </span>}
      </span>
      <span role="gridcell" className={`gym-col-e1rm${row.best ? ' is-best' : ''}`}
        aria-label={row.e1rm !== null && row.best ? t('gym.logbook.bestEstimate', { value: estimateReading(row.e1rm, unit) }) : undefined}>
        {row.e1rm !== null && <>{row.best && <i className="gym-best-dot" aria-hidden="true" />}{estimateReading(row.e1rm, unit)}</>}
      </span>
      <span role="gridcell" className="gym-col-menu">{editor && (lead || !narrow) && <DayMenu band={band} editor={editor} quiet={!lead} />}</span>
      {editing?.refusal && editing.sessionId === band.sessionId && editing.exerciseId === row.exerciseId
        && <p className="gym-move-refusal" role="alert">{editing.refusal}</p>}
    </div>
  );
}

// One set: its reading, the ditto ink when it repeats the set before, a mark when it holds a note. The owner's opens in place
// for load and reps (Enter or leaving it saves, Escape restores), on a phone as the Fix set sheet.
function SetCell({ band, row, cell, index, name, basis, cells }) {
  const { editor, narrow, unit, editing, setEditing, done, grid } = cells;
  const held = Boolean(cell.setId && editor?.held(cell.setId));
  const editable = Boolean(editor?.editable(band)) && !held;
  const open = editing?.sessionId === band.sessionId && editing.exerciseId === row.exerciseId && editing.setId === cell.setId;
  const reading = `${cellLoad(cell.weightKg, basis, unit)} × ${cell.reps}`;
  const note = cell.hasNote ? editor?.noteOf(cell.setId) ?? '' : '';
  const label = t('gym.logbook.cellLabel', { ordinal: index + 1, movement: name, reading, noted: cell.hasNote ? 'yes' : 'no' });
  const className = `gym-cell${cell.same ? ' is-ditto' : ''}${held ? ' is-held' : ''}${done === cell.setId ? ' is-done' : ''}`;
  const ordinal = index >= SETS_SHOWN ? <small className="gym-cell-ordinal" aria-hidden="true">{index + 1}</small> : null;
  if (open && !narrow) return <EditingCell band={band} row={row} cell={cell} index={index} name={name} cells={cells} />;
  if (!editable) {
    return <span role="gridcell" className={className} aria-label={label} title={note || undefined}>
      {ordinal}<span aria-hidden="true">{reading}</span>{cell.hasNote && <i className="gym-cell-note" aria-hidden="true" />}
    </span>;
  }
  const move = (event) => {
    const across = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    const down = { ArrowUp: -1, ArrowDown: 1 }[event.key];
    if (across || down) {
      event.preventDefault();
      focusCell(grid.current, event.currentTarget, across ?? 0, down ?? 0);
    }
    if (event.key === 'Delete' || event.key === 'Backspace') { event.preventDefault(); editor.remove(band, row, cell); }
  };
  return (
    <span role="gridcell" className={`${className} is-editable`} title={note || undefined}>
      <button type="button" data-set={cell.setId} data-index={index} aria-label={label} onKeyDown={move}
        onClick={() => (narrow ? editor.openSheet(band, row, cell, index) : setEditing({ sessionId: band.sessionId, exerciseId: row.exerciseId, setId: cell.setId }))}>
        {ordinal}<span aria-hidden="true">{reading}</span>{cell.hasNote && <i className="gym-cell-note" aria-hidden="true" />}
      </button>
      {!narrow && <button type="button" className="gym-cell-remove" tabIndex={-1} aria-label={t('gym.logbook.removeSetOf', { ordinal: index + 1, movement: name })}
        onClick={() => editor.remove(band, row, cell)}><X size={12} aria-hidden="true" /></button>}
    </span>
  );
}

// The open cell: load and reps as two fields, the clicked one selected, the load typed in kilograms as every gym field is.
// Tab runs load → reps → the next set's load. Under it, one button opens the set's details: its note and Remove set. Enter
// saves load, reps and note together, and so does leaving the cell; Escape restores them. A new set is added by Enter alone.
// Whatever lands after the cell has moved on acts on this cell only: the open cell is `editing`'s to name.
function EditingCell({ band, row, cell, index, name, cells }) {
  const { editor, setEditing, setDone, setFocusAfter, grid } = cells;
  const shownLoad = fmtKg(cell.weightKg);
  const storedNote = cell.setId ? editor.noteOf(cell.setId) ?? '' : '';
  const [load, setLoad] = useState(shownLoad);
  const [reps, setReps] = useState(String(cell.reps));
  const [note, setNote] = useState(storedNote);
  const [refusal, setRefusal] = useState(null);
  const [details, setDetails] = useState(false);
  const [hint] = useState(() => firstEdits());
  const box = useRef(null);
  const saving = useRef(false);
  const fresh = cell.setId === null;
  const mine = (current) => current && current.sessionId === band.sessionId && current.exerciseId === row.exerciseId && current.setId === cell.setId;
  const close = (focus) => {
    setEditing((current) => (mine(current) ? null : current));
    if (focus) setFocusAfter(focus);
  };
  const refuse = (sentence) => {
    setRefusal(sentence);
    setEditing((current) => (mine(current) ? { ...current, refusal: sentence } : current));
  };
  const cancel = ({ focus = true } = {}) => { editor.cancelled(); close(focus ? cell.setId ?? lastSetOf(row) : null); };
  const commit = async ({ focus = true, then = null } = {}) => {
    if (saving.current) return;
    const parsed = readSetFields({ weightKg: load, reps, rpe: '', note });
    if (parsed.reason) { editor.inputRefused(); refuse(parsed.reason); return; }
    const weightKg = load === shownLoad ? cell.weightKg : parsed.value.weightKg;
    const changes = { ...(weightKg !== cell.weightKg || fresh ? { weightKg } : {}), ...(parsed.value.reps !== cell.reps || fresh ? { reps: parsed.value.reps } : {}),
      ...(!fresh && note !== storedNote ? { note } : {}) };
    saving.current = true;
    const answer = fresh ? await editor.add(band, row, changes) : await editor.fix(band, row, cell, changes);
    saving.current = false;
    if (answer?.refusal) { refuse(answer.refusal); return; }
    if (!fresh) setDone(cell.setId);
    noteEdit();
    if (then) then();
    else close(focus ? answer?.setId ?? cell.setId : null);
  };
  // Leaving the cell saves it; a new set nobody confirmed with Enter is let go. Focus stays where the person took it.
  const leave = (event) => {
    if (box.current?.contains(event.relatedTarget)) return;
    if (fresh) { cancel({ focus: false }); return; }
    commit({ focus: false });
  };
  const step = (direction) => () => {
    const target = nextEditable(grid.current, box.current, index, direction);
    setEditing((current) => (mine(current) ? (target ? { sessionId: band.sessionId, exerciseId: row.exerciseId, setId: target } : null) : current));
  };
  return (
    <span role="gridcell" ref={box} className={`gym-cell is-open${refusal ? ' is-refused' : ''}`} onBlur={leave}
      onKeyDown={(event) => {
        if (event.target.closest?.('.gym-set-details')) return;
        if (event.key === 'Enter') { event.preventDefault(); commit(); }
        if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); cancel(); }
      }}>
      {hint && <span className="gym-cell-hint" role="note">{t('gym.logbook.cellHint')}</span>}
      <input className="gym-cell-load" inputMode="decimal" autoFocus value={load} aria-label={t('gym.logbook.loadField', { movement: name, ordinal: index + 1, basis: editor.basisOf(row.exerciseId) })}
        aria-invalid={Boolean(refusal)} onFocus={(event) => event.currentTarget.select()}
        onChange={(event) => { setRefusal(null); setLoad(event.target.value); }}
        onKeyDown={(event) => { if (event.key === 'Tab' && event.shiftKey && !fresh && index > 0) { event.preventDefault(); commit({ then: step(-1) }); } }} />
      <span className="gym-cell-times" aria-hidden="true">×</span>
      <input className="gym-cell-reps" inputMode="numeric" value={reps} aria-label={t('gym.logbook.repsCell', { movement: name, ordinal: index + 1 })}
        aria-invalid={Boolean(refusal)} onFocus={(event) => event.currentTarget.select()}
        onChange={(event) => { setRefusal(null); setReps(event.target.value); }}
        onKeyDown={(event) => { if (event.key === 'Tab' && !event.shiftKey && !fresh) { event.preventDefault(); commit({ then: step(1) }); } }} />
      {!fresh && <button type="button" className="gym-cell-details" aria-haspopup="dialog" aria-expanded={details}
        aria-label={t('gym.logbook.setDetails', { ordinal: index + 1, movement: name })} onClick={() => setDetails((shown) => !shown)}>
        <MessageSquare size={14} aria-hidden="true" />
      </button>}
      {details && <SetDetails index={index} name={name} note={note} onNote={(text) => { setRefusal(null); setNote(text); }} onSave={() => commit()}
        onRemove={() => { setDetails(false); close(null); editor.remove(band, row, cell); }}
        onClose={() => { setDetails(false); box.current?.querySelector('input')?.focus(); }} />}
    </span>
  );
}

// The set's details from the open cell: its note (a record of the set, never an instruction) and Remove set. The note is the
// open cell's to keep: it lands with the cell, on Enter or as the cell is left.
function SetDetails({ index, name, note, onNote, onSave, onRemove, onClose }) {
  return (
    <form className="gym-set-details" role="dialog" aria-label={t('gym.logbook.setNamed', { ordinal: index + 1, movement: name })}
      onSubmit={(event) => { event.preventDefault(); onSave(); }}
      onKeyDown={(event) => { if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); onClose(); } }}>
      <p className="gym-set-details-name">{t('gym.logbook.setNamed', { ordinal: index + 1, movement: name })}</p>
      <label>
        <span>{t('gym.logbook.note')}</span>
        <input autoFocus value={note} placeholder={t('gym.logbook.addNote')} onChange={(event) => onNote(event.target.value)} />
      </label>
      <button type="button" className="gym-set-details-remove" onClick={onRemove}>{t('gym.logbook.removeSet')}</button>
    </form>
  );
}

// The set cells a person can open, in the grid's rows: the next one across (`across`) or the nearest in the row above or
// below (`down`), skipping a set its delete holds, which opens nothing.
function focusCell(grid, from, across, down) {
  const rows = [...(grid?.querySelectorAll('[data-cells]') ?? [])];
  const here = rows.findIndex((each) => each.contains(from));
  const index = Number(from.getAttribute('data-index'));
  if (across) {
    const cellsHere = [...rows[here].querySelectorAll('[data-set]')];
    cellsHere[cellsHere.indexOf(from) + across]?.focus();
    return;
  }
  const there = [...(rows[here + down]?.querySelectorAll('[data-set]') ?? [])];
  there.sort((a, b) => Math.abs(Number(a.getAttribute('data-index')) - index) - Math.abs(Number(b.getAttribute('data-index')) - index))[0]?.focus();
}

// The set Tab moves the open cell to: the next or previous set of the row a person can open.
function nextEditable(grid, from, index, direction) {
  const row = [...(grid?.querySelectorAll('[data-cells]') ?? [])].find((each) => each.contains(from));
  const candidates = [...(row?.querySelectorAll('[data-set]') ?? [])].map((each) => ({ setId: each.getAttribute('data-set'), index: Number(each.getAttribute('data-index')) }))
    .filter((each) => (direction > 0 ? each.index > index : each.index < index))
    .sort((a, b) => (direction > 0 ? a.index - b.index : b.index - a.index));
  return candidates[0]?.setId ?? null;
}

const lastSetOf = (row) => row.cells.at(-1)?.setId ?? null;

// The day's menu, from its band and from a row of it: Edit workout, Share workout, Session review, then Discard workout in
// alarm ink, and the plan snapshot line under them. Which acts a day offers is the editor's to say.
function DayMenu({ band, editor, quiet = false }) {
  const [open, setOpen] = useState(false);
  const [sharing, setSharing] = useState(false);
  const box = useRef(null);
  const menu = open ? editor.dayMenu(band) : null;
  useEffect(() => {
    if (!open) return undefined;
    box.current?.querySelector('[role="menuitem"]')?.focus();
    const away = (event) => { if (!box.current?.contains(event.target)) { setOpen(false); setSharing(false); } };
    document.addEventListener('pointerdown', away);
    return () => document.removeEventListener('pointerdown', away);
  }, [open]);
  const shut = () => { setOpen(false); setSharing(false); box.current?.querySelector('.gym-menu-open')?.focus(); };
  return (
    <span className={`gym-menu${quiet ? ' is-quiet' : ''}`} ref={box} onKeyDown={(event) => {
      if (event.key === 'Escape' && open) { event.preventDefault(); event.stopPropagation(); shut(); }
      const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
      if (!step || !open) return;
      event.preventDefault();
      const items = [...(box.current?.querySelectorAll('[role="menuitem"]') ?? [])];
      items[(items.indexOf(document.activeElement) + step + items.length) % items.length]?.focus();
    }}>
      <button type="button" className="gym-menu-open" aria-haspopup="menu" aria-expanded={open}
        aria-label={t('gym.logbook.dayMenu', { day: dayLabel(band.startedAt) })} onClick={() => setOpen((shown) => !shown)}>
        <MoreHorizontal size={16} aria-hidden="true" />
      </button>
      {open && !sharing && <span className="gym-menu-list" role="menu">
        {menu.items.map((item) => <button key={item.id} type="button" role="menuitem" className={item.danger ? 'is-danger' : undefined}
          onClick={() => { if (item.id === 'share') { setSharing(true); return; } shut(); item.run(); }}>
          {React.createElement(MENU_ICONS[item.id], { size: 16, 'aria-hidden': 'true' })}{item.label}
        </button>)}
        {menu.footer}
      </span>}
      {open && sharing && <span className="gym-menu-list is-share" role="dialog" aria-label={t('gym.logbook.shareWorkout')}>{menu.share}</span>}
    </span>
  );
}

// A weigh-in on a day with no workout: an outlined band of its own, the date and the weight opening its sheet, and ⋯ with
// Fix weigh-in and Delete weigh-in.
function WeighInBand({ band, editor, unit }) {
  const weight = bodyReading(band.weightKg, unit);
  return (
    <div role="rowgroup" className="gym-day is-weigh-in" data-day={band.day}>
      <div role="row" className="gym-day-band">
        <span role="rowheader" className="gym-col-date">{dayOf(band.day)}</span>
        <span role="gridcell" className="gym-day-facts">
          {editor
            ? <button type="button" className="gym-fact is-door" aria-label={t('gym.logbook.fixWeighInOf', { day: dayOf(band.day), weight, unit })}
              onClick={() => editor.weighIn(band.day)}><PersonStanding size={14} aria-hidden="true" />{weight}</button>
            : <span className="gym-fact"><PersonStanding size={14} aria-hidden="true" />{weight}</span>}
        </span>
        <span role="gridcell" className="gym-col-menu">{editor && <WeighInMenu day={band.day} editor={editor} />}</span>
      </div>
    </div>
  );
}

// Bodyweight's row: the date, that day's routine when one was trained, the weight, its change and the days since the one
// before. The row opens the weigh-in's sheet; ⋯ holds Fix and Delete.
function WeighInRow({ band, editor, unit, narrow }) {
  const weight = bodyReading(band.weightKg, unit);
  const since = band.sinceDays === null ? '' : t('gym.logbook.sinceDays', { count: band.sinceDays });
  const name = t('gym.logbook.weighInRow', { day: dayOf(band.day), weight, unit, change: changeReading(band.changeKg, unit) || 'none', since: since || 'none' });
  return (
    <div role="rowgroup" className="gym-day is-weight" data-day={band.day}>
      <div role="row" className="gym-weight-row">
        <span role="rowheader" className="gym-col-date">
          {editor ? <button type="button" className="gym-weight-door" aria-label={name} onClick={() => editor.weighIn(band.day)}>{dayOf(band.day)}</button>
            : dayOf(band.day)}
        </span>
        <span role="gridcell" className="gym-col-routine">{band.routineName ?? ''}</span>
        <span role="gridcell" className="gym-col-set is-weight">{weight}</span>
        <span role="gridcell" className="gym-col-set is-change">{changeReading(band.changeKg, unit)}</span>
        {!narrow && <span role="gridcell" className="gym-col-set is-since">{since}</span>}
        <span role="gridcell" className="gym-col-menu">{editor && !narrow && <WeighInMenu day={band.day} editor={editor} />}</span>
      </div>
    </div>
  );
}

function WeighInMenu({ day, editor }) {
  const [open, setOpen] = useState(false);
  const box = useRef(null);
  useEffect(() => {
    if (!open) return undefined;
    box.current?.querySelector('[role="menuitem"]')?.focus();
    const away = (event) => { if (!box.current?.contains(event.target)) setOpen(false); };
    document.addEventListener('pointerdown', away);
    return () => document.removeEventListener('pointerdown', away);
  }, [open]);
  return (
    <span className="gym-menu" ref={box} onKeyDown={(event) => { if (event.key === 'Escape' && open) { event.preventDefault(); event.stopPropagation(); setOpen(false); } }}>
      <button type="button" className="gym-menu-open" aria-haspopup="menu" aria-expanded={open} aria-label={t('gym.logbook.weighInMenu', { day: dayOf(day) })}
        onClick={() => setOpen((shown) => !shown)}><MoreHorizontal size={16} aria-hidden="true" /></button>
      {open && <span className="gym-menu-list" role="menu">
        <button type="button" role="menuitem" onClick={() => { setOpen(false); editor.weighIn(day); }}>{t('gym.logbook.fixWeighIn')}</button>
        <button type="button" role="menuitem" className="is-danger" onClick={() => { setOpen(false); editor.removeWeighIn(day); }}>{t('gym.bodyweight.delete')}</button>
      </span>}
    </span>
  );
}

// The last row of the loaded log: Load older, Loading…, a failed page with its retry, or End of history. Older pages load
// on their own as the foot comes near the view.
function TableFoot({ foot }) {
  const row = useRef(null);
  useEffect(() => {
    if (foot.state !== 'more' || typeof IntersectionObserver === 'undefined') return undefined;
    const watch = new IntersectionObserver((entries) => { if (entries.some((entry) => entry.isIntersecting)) foot.onLoad(); }, { rootMargin: '600px 0px' });
    if (row.current) watch.observe(row.current);
    return () => watch.disconnect();
  }, [foot.state, foot.onLoad]);
  if (!foot.state) return null;
  return (
    <div role="rowgroup" className="gym-log-foot" ref={row}>
      <div role="row"><span role="gridcell">
        {foot.state === 'more' && <Button variant="secondary" size="sm" onClick={foot.onLoad}>{t('gym.log.loadOlder')}</Button>}
        {foot.state === 'loading' && <span className="gym-quiet">{t('gym.log.loadingOlder')}</span>}
        {foot.state === 'failed' && <button type="button" className="gym-foot-retry" onClick={foot.onLoad}>{t('gym.log.olderFailed')}</button>}
        {foot.state === 'end' && <span className="gym-quiet">{t('gym.log.historyEnd')}</span>}
      </span></div>
    </div>
  );
}

// The opening log: skeleton bands and rows under the heads, the page's one shimmer.
export function TableSkeleton() {
  return (
    <div className="gym-log-skeleton" aria-hidden="true">
      {[6, 5].map((rows, band) => <div className="gym-day" key={band}>
        <div className="gym-day-band"><i /><i /><i /></div>
        {Array.from({ length: rows }, (_, row) => <div className="gym-move" key={row}><i /><i /><i /><i /></div>)}
      </div>)}
    </div>
  );
}

// How many of a viewer's first edits still show the cell's hint; a per-browser nicety, quiet when storage is out of reach.
function firstEdits() {
  try { return Number(globalThis.localStorage?.getItem(HINT_KEY) ?? 0) < HINT_EDITS; } catch { return false; }
}

function noteEdit() {
  try {
    const seen = Number(globalThis.localStorage?.getItem(HINT_KEY) ?? 0);
    if (seen < HINT_EDITS) globalThis.localStorage?.setItem(HINT_KEY, String(seen + 1));
  } catch { /* the hint is a nicety */ }
}

