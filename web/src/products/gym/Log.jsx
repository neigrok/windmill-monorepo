import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { PersonStanding, Plus, Rows3, Share2 } from 'lucide-react';
import { Button, useMediaQuery } from '../../design-system/index.js';
import { Id } from '../../platform/domain-kit/entities.js';
import { registerRoomActions } from '../../shell/roomActions.js';
import { Back } from './Back.jsx';
import { failureReason, GymRefusal } from './errors.js';
import { useBodyweight, WeighInSheet, BodyweightChart } from './bodyweight/Bodyweight.jsx';
import { deleteFailure, fixFailure } from './fix.js';
import { FixSheet } from './FixSheet.jsx';
import { t } from './i18n/index.js';
import { BACKFILL_HREF, dayLabel, finishHref, loadBasisLabel, planFrozenLabel, ROUTINES_HREF, routineNameOf, sessionHref } from './log.js';
import { mintId } from './mint.js';
import { ShareWorkout } from './share/ShareWorkout.jsx';
import { useGymRead } from './useGymRead.js';
import { useDomainRead } from './useDomainRead.js';
import { inLoggedOrder, TrainingSet } from './domain/training.js';
import { TrainingHistory } from './domain/trainingHistory.js';
import { deviceZone, logStep, useGymApi } from './gymRuntime.js';
import { BODYWEIGHT_ONLY, emptyHistoryLine, historyHref, historyQuery, historyScope, historyTotals, monthLabel, withoutRows } from './logbook/history.js';
import { useHistory, useHistoryDates } from './logbook/useHistory.js';
import { DateList, FilterControl, MovementList, RoutineList } from './logbook/Filters.jsx';
import { LogTable, TableSkeleton } from './logbook/LogTable.jsx';
import { logTable } from './logbook/table.js';
import { KG, weightUnit } from './units.js';
import { WorkoutEditor } from './correction/WorkoutEditor.jsx';
import { CompactCards, MovementRail, ProgressCards } from './progress/Progress.jsx';
import { consistencyLine, progressSnapshot } from './progress/progress.js';
import { InThisBrowser } from './recovery/InThisBrowser.jsx';
import { Exercise } from './domain/catalogue.js';

const openShareLog = () => { window.location.hash = '#/gym/share-log'; };
const openBackfill = () => { window.location.hash = BACKFILL_HREF; };

// A write the log refused names what refused it; one that broke names nothing.
function outcomeOf(error) {
  if (!(error instanceof GymRefusal)) return { outcome: 'failed' };
  return { outcome: 'refused', code: error.code === 'not-writable' ? 'not-writable' : 'domain' };
}

// The log (WL): the account's training as a paper table under the shell bar, filtered from its column heads, weigh-ins woven
// in by day, and progress in a rail beside it. Its verbs — Share log, Weigh in, Add past workout — stand in the shell bar
// while it shows. Signed out (`anonymous`) its doors that are server commands are not drawn (R-5, WD8.2): Add past workout,
// Share log, and a finished workout's edits and share. An old address of a workout (`sessionId`) opens the log at that day
// and outlines it; with `fixSetId`, on that set; with `edit`, the workout's editor.
export function LogList({ log, signedIn = false, anonymous = false, hash = '#/gym/log', sessionId = null, fixSetId = null, edit = false }) {
  if (edit && sessionId) return <WorkoutEdit key={sessionId} id={sessionId} log={log} from={historyHref(historyQuery(hash))} anonymous={anonymous} />;
  return <TheLog log={log} signedIn={signedIn} anonymous={anonymous} hash={hash} sessionId={sessionId} fixSetId={fixSetId} />;
}

function TheLog({ log, signedIn, anonymous, hash, sessionId, fixSetId }) {
  const api = useGymApi();
  const filters = historyQuery(hash);
  const bodyweightOnly = filters.only === BODYWEIGHT_ONLY;
  const view = bodyweightOnly ? 'bodyweight' : filters.exercise ? 'folded' : 'days';
  const narrow = useMediaQuery('(width < 760px)');
  const railFits = useMediaQuery('(min-width: 1360px)', true);
  const history = useHistory(filters);
  const dates = useHistoryDates(filters);
  const weights = useBodyweight(log);
  const unit = weights.unit ?? weightUnit();
  const [weighing, setWeighing] = useState(null);
  const [sheet, setSheet] = useState(null);
  const reads = useDomainRead((read) => {
    const training = new TrainingHistory(read);
    return {
      hasSessions: training.hasStoredSessions(historyScope(filters)), isComplete: read.firstPullComplete(),
      notes: new Map(read.repository(TrainingSet).all('drawn').flatMap((set) => (set.note ? [[set.id.record, set.note]] : []))),
      trained: training.finished.map((session) => ({ startedAt: session.startedAt.ms, routineName: session.name ?? '' })),
    };
  }, [filters.year, filters.month, filters.exercise, filters.routine, log.progress?.data]);
  const hiddenSessions = log.hidden('session');
  const settledSets = log.gone('set');
  const heldSets = new Set([...log.hidden('set')].filter((id) => !settledSets.has(id)));
  // A set its delete window holds stays in its row, struck through, until the window closes; the drawn log has let it go.
  const held = useDomainRead((read) => read.repository(TrainingSet).all('stored').filter((set) => heldSets.has(set.id.record))
    .map((set) => ({ id: set.id.record, sessionId: set.sessionId.record, exerciseId: set.exerciseId.record, weightKg: set.weightKg, reps: set.reps,
      completedAt: set.completedAt.ms })), [[...heldSets].sort().join()]);
  const sessions = (history.data?.sessions ?? []).filter((session) => !hiddenSessions.has(session.id)).map((session) => {
    const kept = (held.data ?? []).filter((set) => set.sessionId === session.id && !session.sets.some((each) => each.id === set.id));
    return kept.length ? { ...session, sets: [...session.sets, ...kept] } : session;
  });
  const notes = reads.data?.notes ?? new Map();
  const complete = reads.phase === 'ready' && reads.data.isComplete;
  const firstPull = reads.phase === 'ready' && !complete;
  const bands = useMemo(() => logTable({
    sessions: bodyweightOnly ? reads.data?.trained ?? [] : sessions, next: history.data?.next ?? null, weighIns: weights.rows,
    catalog: log.catalog, progress: log.progress?.data ?? null, filters, notes: new Set(notes.keys()), zone: deviceZone,
  }), [history.data, weights.rows, log.catalog, log.progress?.data, hash, reads.data, hiddenSessions.size, held.data]);
  const filtered = Boolean(filters.year || filters.exercise || filters.routine || bodyweightOnly);
  const from = historyHref(filters);

  const moveFilter = (change, filter) => {
    const cleared = Object.values(change).every((value) => !value);
    logStep('gym_log_filter', { filter, action: cleared ? 'clear' : 'apply' });
    window.location.hash = historyHref(filters, { ...change, selected: null });
  };
  const clearAll = () => {
    for (const [filter, set] of [['date', filters.year], ['routine', filters.routine], ['movement', filters.exercise], ['bodyweight', bodyweightOnly]]) {
      if (set) logStep('gym_log_filter', { filter, action: 'clear' });
    }
    window.location.hash = historyHref(filters, { year: null, month: null, exercise: '', routine: '', only: '', selected: null });
  };

  const weighIn = useCallback(() => { logStep('gym_action', { screen: 'log', action: 'open', item: 'weigh_in' }); setWeighing({ day: null }); }, []);
  const lease = useRef(null);
  useEffect(() => {
    lease.current = registerRoomActions();
    return () => lease.current.release();
  }, []);
  useEffect(() => {
    lease.current?.publish([
      ...(signedIn ? [{ id: 'share-log', label: t('gym.log.shareLog'), icon: Share2, onSelect: openShareLog }] : []),
      { id: 'weigh-in', label: t('gym.bodyweight.weighIn'), icon: PersonStanding, onSelect: weighIn },
      ...(!anonymous ? [{ id: 'past-workout', label: t('gym.log.addPastWorkout'), icon: Plus, labelled: true, onSelect: openBackfill }] : []),
    ]);
  }, [signedIn, anonymous, weighIn]);

  // An old address of a workout lands on its day: pages load until it is read or the log ends without it.
  const found = sessionId ? bands.some((band) => band.sessionId === sessionId) : true;
  useEffect(() => {
    if (!found && history.phase === 'ready' && history.data?.next && history.more === 'idle') history.load();
  }, [found, history.phase, history.more, history.data]);
  const fixing = sessionId && fixSetId ? bands.find((band) => band.sessionId === sessionId) : null;
  useEffect(() => {
    if (!narrow || !fixing || sheet) return;
    const row = fixing.rows.find((each) => each.cells.some((cell) => cell.setId === fixSetId));
    const index = row?.cells.findIndex((cell) => cell.setId === fixSetId) ?? -1;
    if (row && !anonymous) setSheet({ band: fixing, row, cell: row.cells[index], index });
  }, [Boolean(fixing), narrow]);

  const editor = useMemo(() => ({
    from,
    editable: () => !anonymous,
    held: (setId) => heldSets.has(setId),
    basisOf: (exerciseId) => loadBasisLabel(log.catalog.find((exercise) => exercise.id === exerciseId) ?? null, 0, KG),
    noteOf: (setId) => notes.get(setId) ?? null,
    cancelled: () => logStep('gym_log_cell', { action: 'cancel' }),
    async fix(band, row, cell, changes) {
      if (Object.keys(changes).length === 0) { logStep('gym_log_cell', { action: 'commit', outcome: 'unchanged' }); return null; }
      try {
        await api.fixSet(band.sessionId, cell.setId, changes);
        logStep('gym_log_cell', { action: 'commit', outcome: 'ok' });
        return null;
      } catch (error) {
        logStep('gym_log_cell', { action: 'commit', ...outcomeOf(error) });
        if (['unknown-record', 'record-dead'].includes(error.code)) { log.say(fixFailure(error)); return null; }
        return fixFailure(error);
      }
    },
    async add(band, row, values) {
      try {
        await api.correctSession(band.sessionId, await withSetAdded(api, band.sessionId, row.exerciseId, values));
        logStep('gym_log_set', { action: 'add', outcome: 'ok' });
        return null;
      } catch (error) {
        logStep('gym_log_set', { action: 'add', ...outcomeOf(error) });
        return error.sentence || t('gym.logbook.setNotAdded', { reason: failureReason(error) });
      }
    },
    remove(band, row, cell) {
      log.holdDelete({ kind: 'set', id: cell.setId, refused: (error) => log.say(deleteFailure(error)) });
      logStep('gym_log_set', { action: 'remove', outcome: 'ok' });
    },
    openSheet: (band, row, cell, index) => setSheet({ band, row, cell, index }),
    dayMenu: (band) => ({
      items: [
        ...(!anonymous ? [{ id: 'edit', label: t('gym.log.editWorkout'),
          run: () => { window.location.hash = `${sessionHref(band.sessionId)}/edit?from=${encodeURIComponent(from)}`; } }] : []),
        ...(signedIn ? [{ id: 'share', label: t('gym.logbook.shareWorkout') }] : []),
        { id: 'review', label: t('gym.logbook.sessionReview'), run: () => { window.location.hash = finishHref(band.sessionId); } },
        { id: 'discard', label: t('gym.logbook.discardWorkout'), danger: true,
          run: () => log.holdDelete({ kind: 'session', id: band.sessionId, refused: (error) => log.say(t('gym.log.sessionNotDiscarded', { reason: failureReason(error) })) }) },
      ],
      footer: <PlanLine id={band.sessionId} />,
      share: signedIn ? <ShareWorkout sessionId={band.sessionId} /> : null,
    }),
    weighIn: (day) => setWeighing({ day }),
    removeWeighIn: (day) => weights.remove(day),
  }), [api, anonymous, signedIn, from, heldSets, notes, log, weights]);

  const exerciseName = log.catalog.find((exercise) => exercise.id === filters.exercise)?.name ?? (filters.exercise ? t('gym.log.unknownMovement') : null);
  const routineName = (history.data?.routines ?? []).find((routine) => routine.id === filters.routine)?.name ?? (filters.routine ? t('gym.logbook.otherRoutine') : null);
  const dateValue = filters.year ? (filters.month ? monthLabel(filters.year, filters.month) : String(filters.year)) : null;
  const movementOptions = useMemo(() => {
    const progress = progressSnapshot(log.progress?.data ?? null, Date.now());
    const lastTrained = (id) => progress.movement(new Id(id, Exercise)).sessions.at(-1)?.startedAt.ms ?? 0;
    return [...(history.data?.exercises ?? [])].sort((a, b) => lastTrained(b.id) - lastTrained(a.id) || a.name.localeCompare(b.name));
  }, [history.data?.exercises, log.progress?.data]);
  const controls = {
    date: <FilterControl kind="date" label={t('gym.logbook.date')} value={dateValue} narrow={narrow}
      onClear={() => moveFilter({ year: null, month: null }, 'date')}
      list={(close) => <DateList months={dates.months} year={filters.year} month={filters.month} failure={dates.failure} onRetry={dates.retry}
        onPick={(change) => { close(false); moveFilter(change, 'date'); }} />} />,
    routine: <FilterControl kind="routine" label={t('gym.log.filterRoutine')} value={routineName} narrow={narrow}
      onClear={() => moveFilter({ routine: '' }, 'routine')}
      list={(close) => <RoutineList options={history.data?.routines ?? []} value={filters.routine} total={filters.routine ? null : history.data?.summary?.sessions ?? null}
        onPick={(routine) => { close(false); moveFilter({ routine }, 'routine'); }} />} />,
    movement: <FilterControl kind="movement" label={t('gym.log.filterMovement')} value={bodyweightOnly ? t('gym.bodyweight.title') : exerciseName} narrow={narrow}
      onClear={() => (bodyweightOnly ? moveFilter({ only: '' }, 'bodyweight') : moveFilter({ exercise: '' }, 'movement'))}
      list={(close) => <MovementList options={movementOptions} value={bodyweightOnly ? BODYWEIGHT_ONLY : filters.exercise}
        bodyweight={{ id: BODYWEIGHT_ONLY, count: weights.rows.length }}
        onPick={(id) => { close(false); if (id === BODYWEIGHT_ONLY) moveFilter({ only: BODYWEIGHT_ONLY }, 'bodyweight'); else moveFilter({ exercise: id }, 'movement'); }} />} />,
  };

  const summary = history.data?.summary ? withoutRows(history.data.summary, (history.data.sessions ?? []).filter((session) => hiddenSessions.has(session.id))) : null;
  const ready = history.phase === 'ready';
  const opening = !ready && !history.data && !firstPull;
  // The empty stance is the account's, read from the store: a delete's window decides which rows are drawn, never this.
  const empty = !bodyweightOnly && ready && complete && bands.length === 0 && !reads.data.hasSessions;
  // Before the first pull the log claims no totals and no end: what this browser holds may be part of the history.
  const caption = bodyweightOnly ? t('gym.logbook.weighInTotals', { count: weights.rows.length, unit })
    : opening ? t('gym.log.opening')
    : !complete ? null
    : summary && summary.sessions > 0 ? historyTotals(summary, unit)
    : t('gym.logbook.loadsIn', { unit });
  const foot = bodyweightOnly || !ready || !sessions.length ? null
    : { state: history.data?.next ? ({ idle: 'more', loading: 'loading', failed: 'failed' }[history.more]) : complete ? 'end' : null, onLoad: history.load };
  const notice = sessionId && !found && ready && complete && !history.data?.next
    ? <>{filtered ? t('gym.log.outsideFilters') : t('gym.log.sessionAbsent')}{filtered && <> <a href={historyHref(filters, { year: null, month: null, exercise: '', routine: '', only: '' })}>{t('gym.log.clearFilters')}</a></>}</>
    : null;
  const chips = [
    dateValue && ['date', dateValue, () => moveFilter({ year: null, month: null }, 'date')],
    routineName && ['routine', routineName, () => moveFilter({ routine: '' }, 'routine')],
    exerciseName && ['movement', exerciseName, () => moveFilter({ exercise: '' }, 'movement')],
    bodyweightOnly && ['bodyweight', t('gym.bodyweight.title'), () => moveFilter({ only: '' }, 'bodyweight')],
  ].filter(Boolean);

  const rail = bodyweightOnly ? <BodyweightChart weights={weights} compact={!railFits} onPick={(day) => setWeighing({ day })} />
    : filters.exercise ? (railFits ? <MovementRail id={filters.exercise} log={log} name={exerciseName} from={{ screen: 'log', href: from }} />
      : <CompactCards log={log} from={{ screen: 'log', href: from }} only={filters.exercise} />)
    : railFits ? <ProgressRail log={log} from={from} complete={complete} /> : <CompactCards log={log} from={{ screen: 'log', href: from }} />;

  return (
    <section className={`gym-log is-${view}${narrow ? ' is-narrow' : ''}${railFits ? ' has-rail' : ''}`}>
      <div className="gym-log-main">
        {signedIn && narrow && <InThisBrowser log={log} placement="narrow" />}
        {narrow && <div className="gym-log-chips">{controls.date}{controls.routine}{controls.movement}</div>}
        {!railFits && rail}
        <div className="gym-log-caption">
          {!narrow && chips.length > 0 && <span className="gym-log-filters">
            {chips.map(([kind, value, clear]) => <span className="gym-log-chip" key={kind}>{value}
              <button type="button" aria-label={t('gym.logbook.clearFilter', { filter: value })} onClick={clear}>×</button></span>)}
            <button type="button" className="gym-log-clear" onClick={clearAll}>{t('gym.logbook.clearAll')}</button>
          </span>}
          {caption && <span className="gym-log-count">{caption}</span>}
          <button type="button" className="gym-log-density" aria-pressed={filters.density === 'compact'}
            aria-label={filters.density === 'compact' ? t('gym.log.comfortableRows') : t('gym.log.compactRows')} title={filters.density === 'compact' ? t('gym.log.comfortableRows') : t('gym.log.compactRows')}
            onClick={() => { window.location.hash = historyHref(filters, { density: filters.density === 'compact' ? 'comfortable' : 'compact' }); }}>
            <Rows3 size={16} aria-hidden="true" />
          </button>
        </div>
        <LogTable bands={opening || history.failure ? [] : bands} view={view} heads={narrow ? null : controls} narrow={narrow} density={filters.density} unit={unit}
          foot={foot} highlight={sessionId} focusSet={narrow ? null : fixSetId} notice={notice} editor={editor} />
        {opening && <TableSkeleton />}
        {firstPull && <p className="gym-log-state gym-first-pull" role="status">{t('gym.common.gettingLog')}</p>}
        {history.failure && <p className="gym-log-state gym-read-failed">{t('gym.log.readFailed')} <Button size="sm" variant="secondary" onClick={history.retry}>{t('gym.common.retry')}</Button></p>}
        {empty && !filtered && <div className="gym-log-state gym-log-empty">
          <p className="gym-log-empty-title">{t('gym.logbook.emptyTitle')}</p>
          <p>{t('gym.logbook.emptyLine')}</p>
          <Button variant="secondary" size="sm" href={ROUTINES_HREF}>{t('gym.logbook.openRoutines')}</Button>
        </div>}
        {empty && !filtered && <div className="gym-log-ruled" aria-hidden="true" />}
        {bodyweightOnly && weights.phase === 'ready' && weights.weights?.stance === 'empty' && <div className="gym-log-state gym-log-empty">
          <p className="gym-log-empty-title">{t('gym.bodyweight.empty')}</p><p>{t('gym.bodyweight.emptyLine')}</p>
        </div>}
        {empty && filtered && <div className="gym-log-state gym-log-empty">
          <p>{emptyHistoryLine(filters, log.catalog, history.data?.routines ?? [])}</p>
          <Button variant="secondary" size="sm" onClick={clearAll}>{t('gym.log.clearFilters')}</Button>
        </div>}
      </div>
      {railFits && <aside className="gym-log-rail" aria-label={t('gym.log.progressTitle')}>
        {signedIn && <InThisBrowser log={log} placement="wide" />}
        {rail}
      </aside>}
      {weighing && <WeighInSheet key={weighing.day ?? 'new'} unit={unit}
        entry={weighing.day ? weights.rows.find((row) => row.dateLocal === weighing.day) ?? null : null} fixedDate={weighing.day}
        onSave={async (write) => { const refused = await weights.save(write); if (!refused) setWeighing(null); return refused; }}
        onDelete={weighing.day ? (day) => { weights.remove(day); setWeighing(null); } : null}
        onClose={() => setWeighing(null)} />}
      {sheet && <FixSheet key={sheet.cell.setId} set={sheet.cell} ordinal={sheet.index + 1} movement={sheet.row.name ?? t('gym.log.unknownMovement')}
        day={dayLabel(sheet.band.startedAt)} exercise={log.catalog.find((exercise) => exercise.id === sheet.row.exerciseId) ?? null}
        note={notes.get(sheet.cell.setId) ?? ''}
        onSave={async (changes) => { const refused = await editor.fix(sheet.band, sheet.row, sheet.cell, changes); if (!refused) setSheet(null); return refused; }}
        onDelete={() => { editor.remove(sheet.band, sheet.row, sheet.cell); setSheet(null); }}
        onClose={() => { editor.cancelled(); setSheet(null); }} />}
    </section>
  );
}

function ProgressRail({ log, from, complete }) {
  const consistency = consistencyLine(log.progress?.data);
  return <>
    <div className="gym-progress-head"><h2 className="gym-section-title">{t('gym.log.progressTitle')}</h2>
      {consistency && <p className="gym-consistency">{consistency}</p>}
      {complete && !consistency && !log.progress?.data?.sessions?.length && <p className="gym-consistency">{t('gym.logbook.chartsStart')}</p>}
    </div>
    <ProgressCards log={log} from={{ screen: 'log', href: from }} />
  </>;
}

// The day menu's closing line: the plan the workout started from, frozen at its start.
function PlanLine({ id }) {
  const line = useDomainRead((read) => planFrozenLabel(new TrainingHistory(read).session(id)?.session ?? null), [id]);
  return line.data ? <span className="gym-menu-footer">{line.data}</span> : null;
}

// A finished workout with one set more: its sets as the log holds them, notes and stored ratings untouched, the new one after
// its movement's last, each movement's sets numbered in logged order.
async function withSetAdded(api, sessionId, exerciseId, { weightKg, reps }) {
  const detail = await api.session(sessionId);
  const { session } = detail;
  const last = detail.sets.filter((set) => set.exerciseId === exerciseId).sort(inLoggedOrder).at(-1);
  const completedAt = Math.min(session.finishedAt, (last?.completedAt ?? session.startedAt) + 1);
  const sets = [...detail.sets, { id: mintId('set_'), exerciseId, weightKg, reps, note: '', completedAt }].sort(inLoggedOrder);
  const positions = new Map();
  return { requestId: mintId('fix_'), startedAt: session.startedAt, finishedAt: session.finishedAt, routineName: routineNameOf(session) ?? '',
    sets: sets.map((set) => {
      const setNumber = (positions.get(set.exerciseId) ?? 0) + 1;
      positions.set(set.exerciseId, setNumber);
      return { id: set.id, exerciseId: set.exerciseId, setNumber, weightKg: set.weightKg, reps: set.reps, completedAt: set.completedAt,
        note: set.note ?? '', ...(set.rpe == null ? {} : { rpe: set.rpe }) };
    }) };
}

// Edit workout from a day's menu: the workout's times, movements and order (WorkoutEditor). A finished workout's corrections
// are server commands, which a signed-out replica never sends (R-5), so signed out the address opens the log at its day.
function WorkoutEdit({ id, log, from, anonymous }) {
  const api = useGymApi();
  const view = useGymRead(() => Promise.all([api.session(id), api.exercises()]).then(([detail, catalog]) => {
    const recovery = api.workoutSave(`correction:${id}`)?.draft;
    const current = detail ?? (recovery ? { session: recovery.session, sets: recovery.sets } : null);
    return current ? { detail: current, catalog } : null;
  }), [id], { sync: true, ready: Boolean(api?.ready) });
  const discard = () => {
    log.holdDelete({ kind: 'session', id, refused: (error) => log.say(t('gym.log.sessionNotDiscarded', { reason: failureReason(error) })) });
    window.location.hash = from;
  };
  if (view.phase === 'loading') return <p className="gym-quiet">{t('gym.log.openingSession')}</p>;
  if (view.phase === 'failed') return <><Back href={from}>{t('gym.log.title')}</Back><p className="gym-read-failed">{t('gym.log.sessionFailed')} <Button variant="secondary" size="sm" onClick={view.retry}>{t('gym.common.retry')}</Button></p></>;
  const correction = api?.workoutSave(`correction:${id}`);
  if (view.phase === 'absent' || anonymous || view.data.detail.session.finishedAt == null || (!correction && log.hidden('session').has(id))) {
    return <TheLog log={log} anonymous={anonymous} hash={from} sessionId={id} />;
  }
  const hidden = log.hidden('set');
  return <WorkoutEditor session={view.data.detail.session} sets={view.data.detail.sets.filter((set) => !hidden.has(set.id))} catalog={view.data.catalog}
    log={log} from={`${sessionHref(id)}?from=${encodeURIComponent(from)}`} onDelete={discard} />;
}
