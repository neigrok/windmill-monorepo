import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { PersonStanding, Plus, Rows3, Share2, X } from 'lucide-react';
import { Button, useMediaQuery } from '../../design-system/index.js';
import { Id } from '../../platform/domain-kit/entities.js';
import { registerRoomActions } from '../../shell/roomActions.jsx';
import { Back } from './Back.jsx';
import { failureReason, GymRefusal, isStoreFailure } from './errors.js';
import { useBodyweight, WeighIn, BodyweightChart } from './bodyweight/Bodyweight.jsx';
import { deleteFailure, fixFailure } from './fix.js';
import { FixSheet } from './FixSheet.jsx';
import { t } from './i18n/index.js';
import { BACKFILL_HREF, dayLabel, finishHref, loadBasisLabel, planFrozenLabel, ROUTINES_HREF, sessionHref } from './log.js';
import { ShareWorkout } from './share/ShareWorkout.jsx';
import { useGymRead } from './useGymRead.js';
import { useDomainRead } from './useDomainRead.js';
import { TrainingSet } from './domain/training.js';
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
// `pagePositions` is the room's memory of where the page stood in each filtered log, so coming back keeps the person's place.
export function LogList({ log, signedIn = false, anonymous = false, hash = '#/gym/log', sessionId = null, fixSetId = null, edit = false, pagePositions = null }) {
  if (edit && sessionId) return <WorkoutEdit key={sessionId} id={sessionId} log={log} from={historyHref(historyQuery(hash))} anonymous={anonymous} />;
  return <TheLog log={log} signedIn={signedIn} anonymous={anonymous} hash={hash} sessionId={sessionId} fixSetId={fixSetId} pagePositions={pagePositions} />;
}

function TheLog({ log, signedIn, anonymous, hash, sessionId, fixSetId, pagePositions = null }) {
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
    catalog: log.catalog, filters, notes: new Set(notes.keys()), marksClosed: true, zone: deviceZone,
  }), [history.data, weights.rows, log.catalog, hash, reads.data, hiddenSessions.size, held.data]);
  const filtered = Boolean(filters.year || filters.exercise || filters.routine || bodyweightOnly);
  const from = historyHref(filters);

  const moveFilter = (change, filter) => {
    const cleared = Object.values(change).every((value) => !value);
    // Bodyweight and a movement or routine exclude each other: each filter a choice drops is told cleared.
    const dropped = cleared ? [] : filter === 'bodyweight' ? [['movement', filters.exercise], ['routine', filters.routine]]
      : filter === 'movement' || filter === 'routine' ? [['bodyweight', bodyweightOnly]] : [];
    for (const [kind, set] of dropped) if (set) logStep('gym_log_filter', { filter: kind, action: 'clear' });
    logStep('gym_log_filter', { filter, action: cleared ? 'clear' : 'apply' });
    window.location.hash = historyHref(filters, { ...change, selected: null });
  };
  const clearAll = () => {
    for (const [filter, set] of [['date', filters.year], ['routine', filters.routine], ['movement', filters.exercise], ['bodyweight', bodyweightOnly]]) {
      if (set) logStep('gym_log_filter', { filter, action: 'clear' });
    }
    window.location.hash = historyHref(filters, { year: null, month: null, exercise: '', routine: '', only: '', selected: null });
  };

  // A weigh-in hangs from the control that opened it: the shell bar's Weigh in, a band's weight, a row, a dot. Pressed again
  // while its weigh-in is open, that control closes it, and nothing is told opened twice.
  const weighingNow = useRef(null);
  weighingNow.current = weighing;
  const toggleWeighing = useCallback((day, opener, action) => {
    if (opener && weighingNow.current?.opener === opener && weighingNow.current.day === day) { setWeighing(null); return; }
    logStep('gym_action', { screen: 'log', action, item: 'weigh_in' });
    setWeighing({ day, opener });
  }, []);
  const weighIn = useCallback((opener = null) => toggleWeighing(null, opener, 'open'), [toggleWeighing]);
  const fixWeighIn = useCallback((day, opener = null) => toggleWeighing(day, opener, 'fix'), [toggleWeighing]);
  // A navigation inside the log — a filter, a day's address — takes the weigh-in's opener with it, and closes it unsaved.
  useEffect(() => { setWeighing(null); }, [hash]);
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

  // The log keeps the person's place: where the page stood in this filtered log is restored on return, older pages loading
  // until the page is long enough to stand there again, and remembered as it scrolls.
  const section = useRef(null);
  const place = useRef({ key: null, pending: false });
  const placeKey = historyHref(filters, { selected: null });
  useEffect(() => {
    const page = section.current?.closest('.gym-scroll');
    if (!page || !pagePositions || sessionId) return;
    if (place.current.key !== placeKey) place.current = { key: placeKey, pending: pagePositions.has(placeKey) };
    if (!place.current.pending || history.phase !== 'ready') return;
    const offset = pagePositions.get(placeKey);
    if (page.scrollHeight - page.clientHeight < offset && history.data?.next) {
      if (history.more === 'idle') history.load();
      return;
    }
    page.scrollTop = offset;
    place.current.pending = false;
  }, [placeKey, sessionId, history.phase, history.more, history.data]);
  useEffect(() => {
    const page = section.current?.closest('.gym-scroll');
    if (!page || !pagePositions || sessionId) return undefined;
    const remember = () => { if (!place.current.pending) pagePositions.set(placeKey, page.scrollTop); };
    page.addEventListener('scroll', remember);
    return () => page.removeEventListener('scroll', remember);
  }, [placeKey, sessionId]);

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
    inputRefused: () => logStep('gym_log_cell', { action: 'commit', outcome: 'refused', code: 'domain' }),
    // A fix answers null as it lands, or `{ refusal }`, the sentence the cell draws.
    async fix(band, row, cell, changes) {
      if (Object.keys(changes).length === 0) { logStep('gym_log_cell', { action: 'commit', outcome: 'unchanged' }); return null; }
      try {
        await api.fixSet(band.sessionId, cell.setId, changes);
        logStep('gym_log_cell', { action: 'commit', outcome: 'ok' });
        return null;
      } catch (error) {
        logStep('gym_log_cell', { action: 'commit', ...outcomeOf(error) });
        if (['unknown-record', 'record-dead'].includes(error.code)) { log.say(fixFailure(error)); return null; }
        return { refusal: fixFailure(error) };
      }
    },
    // An added set answers `{ setId }`, or `{ refusal }`: the log's sentence, never the signal's, for a write this device makes.
    async add(band, row, values) {
      try {
        const setId = await api.addSet(band.sessionId, row.exerciseId, values);
        logStep('gym_log_set', { action: 'add', outcome: 'ok' });
        return { setId };
      } catch (error) {
        logStep('gym_log_set', { action: 'add', ...outcomeOf(error) });
        if (error.sentence) return { refusal: error.sentence };
        return { refusal: error instanceof GymRefusal || isStoreFailure(error) ? t('gym.logbook.setNotAdded', { reason: failureReason(error) }) : t('gym.logbook.setNotAddedPlain') };
      }
    },
    // A removal is told as its hold lands, or as the hold is refused; a set already held is told nothing.
    async remove(band, row, cell) {
      const holding = log.holdDelete({ kind: 'set', id: cell.setId, refused: (error) => log.say(deleteFailure(error)) });
      if (!holding) return;
      try {
        await holding;
        logStep('gym_log_set', { action: 'remove', outcome: 'ok' });
      } catch (error) {
        logStep('gym_log_set', { action: 'remove', ...outcomeOf(error) });
      }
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
    weighIn: fixWeighIn,
    weighing: (day) => weighing?.day === day,
    removeWeighIn: (day) => weights.remove(day),
  }), [api, anonymous, signedIn, from, heldSets, notes, log, weights, fixWeighIn, weighing]);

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

  const summary = history.data?.summary ? withoutRows(history.data.summary, (history.data.sessions ?? []).filter((session) => hiddenSessions.has(session.id)), filters.exercise) : null;
  const ready = history.phase === 'ready';
  const opening = !ready && !history.data && !firstPull;
  // The empty stance is the account's, read from the store: a delete's window decides which rows are drawn, never this.
  const empty = !bodyweightOnly && ready && complete && bands.length === 0 && !reads.data.hasSessions;
  // Before the first pull the log claims no totals and no end: what this browser holds may be part of the history.
  const weighInsShown = bands.filter((band) => band.kind === 'weigh-in').length;
  const caption = bodyweightOnly ? t('gym.logbook.weighInTotals', { count: weighInsShown, unit })
    : opening ? t('gym.log.opening')
    : !complete ? null
    : summary && summary.sessions > 0 ? historyTotals(summary, unit)
    : t('gym.logbook.loadsIn', { unit });
  const foot = bodyweightOnly || !ready || !sessions.length ? null
    : { state: history.data?.next ? ({ idle: 'more', loading: 'loading', failed: 'failed' }[history.more]) : null, onLoad: history.load };
  // An old address of a set the workout no longer holds says so; one of a workout the log does not draw says why.
  const workout = sessionId ? sessions.find((session) => session.id === sessionId) : null;
  const notice = workout && fixSetId && !workout.sets.some((set) => set.id === fixSetId) ? t('gym.fix.setGone')
    : sessionId && !found && ready && complete && !history.data?.next
      ? <>{filtered ? t('gym.log.outsideFilters') : t('gym.log.sessionAbsent')}{filtered && <> <button type="button" className="gym-log-notice-clear" onClick={clearAll}>{t('gym.log.clearFilters')}</button></>}</>
      : null;
  const chips = [
    dateValue && ['date', dateValue, () => moveFilter({ year: null, month: null }, 'date')],
    routineName && ['routine', routineName, () => moveFilter({ routine: '' }, 'routine')],
    exerciseName && ['movement', exerciseName, () => moveFilter({ exercise: '' }, 'movement')],
    bodyweightOnly && ['bodyweight', t('gym.bodyweight.title'), () => moveFilter({ only: '' }, 'bodyweight')],
  ].filter(Boolean);

  const rail = bodyweightOnly ? <BodyweightChart weights={weights} compact={!railFits} onPick={fixWeighIn} />
    : filters.exercise ? (railFits ? <MovementRail id={filters.exercise} log={log} name={exerciseName} from={{ screen: 'log', href: from }} />
      : <CompactCards log={log} from={{ screen: 'log', href: from }} only={filters.exercise} />)
    : railFits ? <ProgressRail log={log} from={from} complete={complete} /> : <CompactCards log={log} from={{ screen: 'log', href: from }} />;

  return (
    <section ref={section} className={`gym-log is-${view}${narrow ? ' is-narrow' : ''}${railFits ? ' has-rail' : ''}`}>
      <div className="gym-log-main">
        {signedIn && narrow && <InThisBrowser log={log} placement="narrow" />}
        {narrow && <div className="gym-log-chips">{controls.date}{controls.routine}{controls.movement}</div>}
        {!railFits && rail}
        <div className="gym-log-caption">
          {!narrow && chips.length > 0 && <span className="gym-log-filters">
            {chips.map(([kind, value, clear]) => <span className="gym-log-chip" key={kind}>{value}
              <button type="button" aria-label={t('gym.logbook.clearFilter', { filter: value })} onClick={clear}><X size={12} aria-hidden="true" /></button></span>)}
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
        {bodyweightOnly && weights.phase === 'ready' && weights.weights?.stance === 'holding' && filters.year && weighInsShown === 0 && <div className="gym-log-state gym-log-empty">
          <p>{t('gym.logbook.noWeighInsIn', { date: dateValue })}</p>
          <Button variant="secondary" size="sm" onClick={clearAll}>{t('gym.log.clearFilters')}</Button>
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
      {weighing && <WeighIn key={weighing.day ?? 'new'} unit={unit} opener={weighing.opener} narrow={narrow}
        entry={weighing.day ? weights.rows.find((row) => row.dateLocal === weighing.day) ?? null : null} fixedDate={weighing.day}
        onSave={async (write) => { const refused = await weights.save(write); if (!refused) setWeighing(null); return refused; }}
        onDelete={weighing.day ? (day) => { weights.remove(day); setWeighing(null); } : null}
        onClose={() => setWeighing(null)} />}
      {sheet && <FixSheet key={sheet.cell.setId ?? 'new'} set={sheet.cell} ordinal={sheet.index + 1} movement={sheet.row.name ?? t('gym.log.unknownMovement')}
        day={dayLabel(sheet.band.startedAt)} exercise={log.catalog.find((exercise) => exercise.id === sheet.row.exerciseId) ?? null}
        note={notes.get(sheet.cell.setId) ?? ''}
        onSave={async (changes) => {
          const answer = sheet.cell.setId ? await editor.fix(sheet.band, sheet.row, sheet.cell, changes) : await editor.add(sheet.band, sheet.row, changes);
          if (!answer?.refusal) setSheet(null);
          return answer?.refusal ?? null;
        }}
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
