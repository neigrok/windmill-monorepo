import React, { useState } from 'react';
import { Minus, Plus } from 'lucide-react';
import { Sheet } from '../../design-system/index.js';
import { t } from './i18n/index.js';
import { isSetNoteOverCap, setNoteCountLabel, setNoteRefusal, showsSetNoteCount } from './fix.js';
import { alsoReadsLabel, fmtKg, loadBasisLabel } from './log.js';
import { KG } from './units.js';
import { readSetFields } from './correction/correction.js';

// Fix set on a phone, from a set of the log (WL.5 · 390): Cancel and Save in its head, the load focused over the reps'
// stepper, the set's note, and Delete set last. The load is typed in kilograms, as every gym field is, and says what it also
// reads in pounds. It sends load, reps and note alone, so a stored rating stays as it is. A cell with no set id is a new set,
// prefilled from the one before it: the sheet is Add a set, Save sends its load and reps, and it has no note and no Delete.
// `set` is the table's cell; `onSave(changes)` answers null when the write landed and the refusal to draw when it did not.
export function FixSheet({ set, ordinal, movement, day, exercise = null, note = '', onSave, onDelete, onClose }) {
  const fresh = set.setId === null;
  const title = fresh ? t('gym.logbook.addSetItem') : t('gym.fix.title');
  const shownLoad = fmtKg(set.weightKg);
  const [load, setLoad] = useState(shownLoad);
  const [reps, setReps] = useState(String(set.reps));
  const [text, setText] = useState(note);
  const [refusal, setRefusal] = useState(null);
  const [busy, setBusy] = useState(false);
  const basis = loadBasisLabel(exercise, 0, KG);
  const noteRefusal = setNoteRefusal(text);
  const step = (by) => {
    const count = Number(reps);
    setRefusal(null);
    setReps(String(Number.isInteger(count) ? Math.max(1, count + by) : set.reps));
  };
  const save = async (event) => {
    event.preventDefault();
    if (busy) return;
    const parsed = readSetFields({ weightKg: load, reps, rpe: '', note: text });
    if (parsed.reason) { setRefusal(parsed.reason); return; }
    const weightKg = load === shownLoad ? set.weightKg : parsed.value.weightKg;
    const changes = fresh ? { weightKg, reps: parsed.value.reps }
      : { ...(weightKg !== set.weightKg ? { weightKg } : {}), ...(parsed.value.reps !== set.reps ? { reps: parsed.value.reps } : {}),
        ...(text !== note ? { note: text } : {}) };
    setBusy(true);
    const refused = await onSave(changes);
    setBusy(false);
    if (refused) setRefusal(refused);
  };
  return (
    <Sheet label={title} onClose={onClose} className="gym-fix-sheet">
      <form onSubmit={save}>
        <header className="gym-fix-sheet-head">
          <button type="button" onClick={onClose} disabled={busy}>{t('gym.common.cancel')}</button>
          <span><strong>{title}</strong><small>{t('gym.logbook.fixSubtitle', { ordinal, movement, day })}</small></span>
          <button type="submit" className="is-save" disabled={busy || Boolean(noteRefusal)}>{t('gym.common.save')}</button>
        </header>
        <label className="gym-fix-sheet-load">
          <input name="weightKg" inputMode="decimal" autoFocus value={load} aria-label={t('gym.fix.loadIn', { basis })} aria-invalid={refusal !== null}
            aria-describedby={refusal ? 'gym-fix-sheet-refusal' : undefined}
            onFocus={(event) => event.currentTarget.select()} onChange={(event) => { setRefusal(null); setLoad(event.target.value); }} />
          <span aria-hidden="true">{basis}</span>
        </label>
        {alsoReadsLabel(set.weightKg) && <p className="gym-fix-sheet-also">{alsoReadsLabel(set.weightKg)}</p>}
        <span className="gym-fix-sheet-reps">
          <button type="button" aria-label={t('gym.logbook.fewerReps')} onClick={() => step(-1)}><Minus size={18} aria-hidden="true" /></button>
          <label>
            <input name="reps" inputMode="numeric" value={reps} aria-label={t('gym.logbook.repsField')} onChange={(event) => { setRefusal(null); setReps(event.target.value); }} />
            <span aria-hidden="true">{t('gym.logbook.repsUnit', { count: Number(reps) || 0 })}</span>
          </label>
          <button type="button" aria-label={t('gym.logbook.moreReps')} onClick={() => step(1)}><Plus size={18} aria-hidden="true" /></button>
        </span>
        {!fresh && <label className="gym-fix-sheet-note">
          <span>{t('gym.logbook.note')}</span>
          <input name="note" value={text} placeholder={t('gym.logbook.addNote')} aria-invalid={Boolean(noteRefusal)} onChange={(event) => { setRefusal(null); setText(event.target.value); }} />
          {showsSetNoteCount(text) && <small className={isSetNoteOverCap(text) ? 'gym-name-count is-over' : 'gym-name-count'}>{setNoteCountLabel(text)}</small>}
        </label>}
        {(refusal || noteRefusal) && <p id="gym-fix-sheet-refusal" className="gym-fix-sheet-refusal" role="alert">{refusal ?? noteRefusal}</p>}
        {!fresh && <button type="button" className="gym-fix-sheet-delete" onClick={onDelete} disabled={busy}>{t('gym.logbook.deleteSet')}</button>}
      </form>
    </Sheet>
  );
}
