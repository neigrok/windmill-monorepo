import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Calendar, Check, Lock } from 'lucide-react';
import { Button, useMediaQuery } from '../../../design-system/index.js';
import { Back } from '../Back.jsx';
import { DateButton } from '../DateButton.jsx';
import { failureReason } from '../errors.js';
import { t } from '../i18n/index.js';
import { historyQuery, historyTotals, monthLabel, sharedRowTotals } from '../logbook/history.js';
import { useHistory, useHistoryDates } from '../logbook/useHistory.js';
import { DateList, FilterControl, MovementList, RoutineList } from '../logbook/Filters.jsx';
import { LogTable } from '../logbook/LogTable.jsx';
import { logTable } from '../logbook/table.js';
import { mintId } from '../mint.js';
import { CompactCards, ProgressCards } from '../progress/Progress.jsx';
import { consistencyLine } from '../progress/progress.js';
import { useGymRead } from '../useGymRead.js';
import { deviceZone, gymFailure, useGymApi } from '../gymRuntime.js';
import { logShareDescription, logShareRequest, publicLogHref, shareHistoryScope, shareDateLabel } from './logShare.js';
import { gymApi } from '../gymApi.js';
import './logShare.css';

export function LogShareScreen() {
  const api = useGymApi();
  const [draft, setDraft] = useState({ mode: 'snapshot', scope: 'all', from: '', until: '' });
  const [preview, setPreview] = useState(null);
  const [previewReady, setPreviewReady] = useState(false);
  const [detail, setDetail] = useState(null);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState('');
  const [copied, setCopied] = useState(false);
  const active = useGymRead(() => gymApi.logShares(), []);
  const historyCount = useGymRead(() => {
    const scope = logShareRequest(draft, 'preview-count');
    if (scope.error) return Promise.resolve(null);
    return api.history({ ...shareHistoryScope(scope.value, { limit: 1 }), projection: 'progress' });
  }, [draft.scope, draft.from, draft.until], { sync: true, ready: Boolean(api?.ready) });
  const identity = useRef(null);
  const previewBox = useRef(null);
  const detailHistory = useGymRead(() => detail?.token && !detail.revoked ? gymApi.sharedLog(detail.token, { limit: 1 }) : Promise.resolve(null), [detail?.id, detail?.revoked]);
  useEffect(() => {
    if (!preview) return;
    const opener = document.activeElement;
    previewBox.current?.showModal?.();
    previewBox.current?.focus();
    const key = (event) => {
      if (event.key === 'Escape') { event.stopPropagation(); setPreview(null); }
      if (event.key !== 'Tab') return;
      const controls = Array.from(previewBox.current?.querySelectorAll('a[href],button:not(:disabled),input,select,[tabindex="0"]') ?? []).filter((element) => element.getClientRects().length);
      const first = controls[0], last = controls.at(-1);
      if (event.shiftKey && (document.activeElement === first || document.activeElement === previewBox.current)) { event.preventDefault(); last?.focus(); }
      else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first?.focus(); }
    };
    window.addEventListener('keydown', key, true);
    return () => {
      window.removeEventListener('keydown', key, true);
      if (opener?.isConnected && opener !== document.body) opener.focus();
      else globalThis.requestAnimationFrame?.(() => document.querySelector?.('.gym-share-commit > button')?.focus());
    };
  }, [Boolean(preview)]);
  const change = (fields) => { setDraft({ ...draft, ...fields }); setPreview(null); identity.current = null; setNote(''); };
  const openPreview = () => {
    if (!identity.current) identity.current = mintId('lsh_');
    const result = logShareRequest(draft, identity.current);
    if (result.error) { setNote(result.error); return; }
    setNote(''); setPreviewReady(false); setPreview(result.value);
  };
  const create = async () => {
    if (!preview || !previewReady || busy) return;
    setBusy(true); setNote('');
    try {
      const share = await gymApi.createLogShare(preview);
      setDetail(share); setPreview(null); active.refresh();
    } catch (error) { setNote(t('gym.share.logNotCreated', { reason: failureReason(error) })); }
    setBusy(false);
  };
  const revoke = async () => {
    if (busy) return;
    setBusy(true); setNote('');
    try { await gymApi.revokeLogShare(detail.id); setDetail({ ...detail, revoked: true }); active.refresh(); }
    catch (error) { setNote(t('gym.share.logNotRevoked', { reason: failureReason(error) })); }
    setBusy(false);
  };
  if (detail) return <section className="gym-log-share is-link">
    <Back href="#/gym/log">{t('gym.share.backToLog')}</Back>
    <header className="gym-share-heading"><h1 className="gym-heading">{t('gym.share.logTitle')}</h1><p className="gym-share-subtitle">{detail.revoked ? t('gym.share.linkRevoked') : t('gym.share.linkReady')}</p></header>
    <div className="gym-share-link-card">
      {detail.revoked ? <><p>{t('gym.share.revokedBody')}</p><p className="gym-share-meta">{t('gym.share.revokedMeta')}</p></> : <>
        <p>{detail.scope === 'all' ? t('gym.share.entireHistoryMode', { mode: detail.mode }) : logShareDescription(detail)}</p>
        {detailHistory.data?.summary && <p className="gym-share-meta">{detailHistory.data.sessions[0]
          ? t('gym.share.completedThrough', { count: detailHistory.data.summary.sessions, day: shareDateLabel(detailHistory.data.sessions[0].startedAt) })
          : t('gym.share.completed', { count: detailHistory.data.summary.sessions })}</p>}
        <p className="gym-share-meta">{t('gym.share.expires', { day: shareDateLabel(detail.expiresAt) })}</p>
        <input className="gym-share-url" readOnly aria-label={t('gym.share.shareLinkLabel')} value={detail.url} onFocus={(event) => event.target.select()} />
        <a className="gym-share-view" href={detail.url} target="_blank" rel="noreferrer">{t('gym.share.viewLog')}</a>
        <p className="gym-share-meta">{t('gym.share.anyoneCanRead')}</p>
        <button type="button" className="gym-log-share-revoke" disabled={busy} onClick={revoke}>{busy ? t('gym.share.revoking') : t('gym.share.revokeLink')}</button>
      </>}
    </div>
    <span className="gym-share-commit">{detail.revoked ? <Button onClick={() => { setDetail(null); setCopied(false); identity.current = null; }}>{t('gym.share.newLink')}</Button> : <Button onClick={async () => {
      try { await navigator.clipboard.writeText(detail.url); setCopied(true); }
      catch { setNote(t('gym.share.copyByHand')); }
    }}>{copied ? t('gym.share.copied') : t('gym.share.copy')}</Button>}</span>
    {note && <p role="status">{note}</p>}
  </section>;
  if (preview) return <dialog className="gym-share-preview" aria-label={t('gym.share.previewLabel')} tabIndex={-1} ref={previewBox} onCancel={(event) => { event.preventDefault(); setPreview(null); }}>
    <div className="gym-share-preview-content">
      <header className="gym-public-head"><span>Windmill</span><span>{t('gym.share.previewTag')}</span><Back href="#/gym/share-log" onClick={(event) => { event.preventDefault(); setPreview(null); }}>{t('gym.share.logTitle')}</Back></header>
      <ReadOnlyLog key={preview.id} preview={preview} onReady={setPreviewReady} />
      {note && <p role="status">{note}</p>}
      <div className="gym-share-preview-actions"><Button disabled={busy || !previewReady} onClick={create}>{busy ? t('gym.share.creating') : t('gym.share.createLink')}</Button></div>
    </div>
  </dialog>;
  const choice = (legend, options, chosen, field) => <fieldset className="gym-share-choice"><legend>{legend}</legend>
    <span className="gym-share-segments">{options.map(([value, label]) => <button type="button" key={value} aria-pressed={chosen === value}
      onClick={() => change({ [field]: value })}>{label}</button>)}</span>
  </fieldset>;
  // A range's end as quiet words over the browser's picker, named with the day it holds.
  const day = (field, label, name) => {
    const shown = draft[field] ? shareDateLabel(new Date(`${draft[field]}T00:00:00`).getTime()) : t('gym.share.chooseDay');
    return <span className="gym-share-date"><span aria-hidden="true">{label}</span>
      <DateButton value={draft[field]} label={name(shown)} onChange={(value) => change({ [field]: value })}>
        <span>{shown}</span><Calendar size={16} aria-hidden="true" />
      </DateButton>
    </span>;
  };
  return <section className="gym-log-share">
    <Back href="#/gym/log">{t('gym.share.backToLog')}</Back>
    <header className="gym-share-heading"><h1 className="gym-heading">{t('gym.share.logTitle')}</h1><p className="gym-share-subtitle">{t('gym.share.logSubtitle')}</p></header>
    <div className="gym-share-scope">
      <div className="gym-share-group">
        {choice(t('gym.share.historyLegend'), [['all', t('gym.share.entireHistory')], ['range', t('gym.share.dateRange')]], draft.scope, 'scope')}
        {draft.scope === 'range' && <div className="gym-share-dates">
          {day('from', t('gym.share.from'), (shown) => t('gym.share.fromDay', { day: shown }))}
          {day('until', t('gym.share.through'), (shown) => t('gym.share.throughDay', { day: shown }))}
        </div>}
        {historyCount.data?.summary && <p className="gym-share-meta">{historyCount.data.sessions[0]
          ? t('gym.share.completedThrough', { count: historyCount.data.summary.sessions, day: shareDateLabel(historyCount.data.sessions[0].startedAt) })
          : t('gym.share.completed', { count: historyCount.data.summary.sessions })}</p>}
      </div>
      <div className="gym-share-group">
        {choice(t('gym.share.updatesLegend'), [['snapshot', t('gym.share.snapshot')], ['live', t('gym.share.liveUpdates')]], draft.mode, 'mode')}
        <p className="gym-share-meta">{draft.mode === 'snapshot' ? t('gym.share.snapshotMeta') : draft.scope === 'range' ? t('gym.share.liveRangeMeta') : t('gym.share.liveMeta')}</p>
      </div>
      <div className="gym-share-disclosure">
        <p className="is-shared"><Check size={16} aria-hidden="true" /><span><strong>{t('gym.share.disclosureTitle')}</strong><span>{t('gym.share.disclosureShared')}</span></span></p>
        <p className="is-private"><Lock size={16} aria-hidden="true" /><span>{t('gym.share.disclosurePrivate')}</span></p>
      </div>
      <div className="gym-log-share-terms"><p>{t('gym.share.anyoneCanRead')}</p><p>{t('gym.share.expiryTerms')}</p></div>
      {note && <p role="alert">{note}</p>}
      <span className="gym-share-commit"><Button onClick={openPreview}>{t('gym.share.preview')}</Button></span>
    </div>
    {(active.phase !== 'ready' || active.data?.length > 0) && <section className="gym-share-active"><h2>{t('gym.share.activeLinks')}</h2>
      {active.phase === 'loading' && <p>{t('gym.share.openingLinks')}</p>}
      {active.phase === 'failed' && <Button variant="secondary" onClick={active.retry}>{t('gym.share.retryLinks')}</Button>}
      {active.data?.map((share) => <button type="button" className="gym-share-active-row" key={share.id} onClick={() => setDetail(share)}><span>{logShareDescription(share)}</span><span>{t('gym.share.expiresRow', { day: shareDateLabel(share.expiresAt) })}</span></button>)}
    </section>}
  </section>;
}

export function SharedLogScreen({ token, hash = globalThis.location?.hash ?? '' }) {
  return <section className="gym-public-log">
    <header className="gym-public-head"><span>Windmill</span><span>{t('gym.share.readOnly')}</span></header>
    <ReadOnlyLog key={token} token={token} hash={hash} />
  </section>;
}

// A log another person reads (WL, read-only): the same table, filtered from the same heads, with no weigh-in, no set note, no
// verb in the shell bar and no cell that opens. A preview reads the owner's log in the scope the link would carry, its filters
// kept in the page rather than the address.
export function ReadOnlyLog({ token = null, preview = null, hash = '', onReady = null }) {
  const localApi = useGymApi();
  const [localFilters, setLocalFilters] = useState({ year: null, month: null, exercise: '', routine: '', only: '', density: 'comfortable', selected: null });
  const filters = { ...(preview ? localFilters : historyQuery(hash)), only: '' };
  const narrow = useMediaQuery('(width < 760px)');
  const railFits = useMediaQuery('(min-width: 1360px)', true);
  const api = useMemo(() => ({ history: (query) => {
    // A shared log that answered 5xx or did not answer is reported; an unknown, revoked or expired link (4xx) is expected.
    if (!preview) {
      return gymApi.sharedLog(token, query).catch((error) => {
        if (!(error?.status >= 400 && error.status < 500)) gymFailure('shared-log', error);
        throw error;
      });
    }
    const scope = shareHistoryScope(preview, query);
    if (scope.from >= scope.until) return Promise.resolve({ sessions: [], summary: { sessions: 0, sets: 0, reps: 0, tonnageKg: 0 }, months: [], exercises: [], routines: [], next: null });
    return localApi.history({ ...scope, projection: 'progress' });
  }, live: Boolean(preview), ready: !preview || Boolean(localApi?.ready) }), [token, preview, localApi]);
  const history = useHistory(filters, api);
  const dates = useHistoryDates(filters, api);
  useEffect(() => { onReady?.(history.phase === 'ready'); }, [history.phase, onReady]);
  const catalog = history.data?.exercises ?? [];
  const bands = useMemo(() => logTable({ sessions: history.data?.sessions ?? [], next: history.data?.next ?? null, catalog,
    filters, zone: deviceZone }), [history.data, hash, localFilters]);
  const share = preview ?? history.data?.share;
  const move = (change) => {
    const next = { ...filters, ...change, selected: null };
    if (preview) setLocalFilters(next);
    else window.location.hash = publicLogHref(token, next);
  };
  useEffect(() => {
    if (filters.selected && history.phase === 'ready' && history.more === 'idle' && history.data?.next && !bands.some((band) => band.sessionId === filters.selected)) history.load();
  }, [filters.selected, history.phase, history.more, history.data]);
  if (history.failure) return <div className="gym-share-unavailable"><h1 className="gym-title">{t('gym.share.logUnavailable')}</h1><p>{t('gym.share.logUnavailableBody')}</p><Button variant="secondary" onClick={history.retry}>{t('gym.common.retry')}</Button></div>;
  const consistency = consistencyLine(history.data?.progress);
  const progressLog = { progress: { phase: 'ready', data: history.data?.progress }, catalog };
  const exerciseName = catalog.find((exercise) => exercise.id === filters.exercise)?.name ?? null;
  const routineName = (history.data?.routines ?? []).find((routine) => routine.id === filters.routine)?.name ?? null;
  const dateValue = filters.year ? (filters.month ? monthLabel(filters.year, filters.month) : String(filters.year)) : null;
  const controls = {
    date: <FilterControl kind="date" label={t('gym.logbook.date')} value={dateValue} narrow={narrow} onClear={() => move({ year: null, month: null })}
      list={(close) => <DateList months={dates.months} year={filters.year} month={filters.month} failure={dates.failure} onRetry={dates.retry}
        onPick={(change) => { close(false); move(change); }} />} />,
    routine: <FilterControl kind="routine" label={t('gym.log.filterRoutine')} value={routineName} narrow={narrow} onClear={() => move({ routine: '' })}
      list={(close) => <RoutineList options={history.data?.routines ?? []} value={filters.routine} total={filters.routine ? null : history.data?.summary?.sessions ?? null}
        onPick={(routine) => { close(false); move({ routine }); }} />} />,
    movement: <FilterControl kind="movement" label={t('gym.log.filterMovement')} value={exerciseName} narrow={narrow} onClear={() => move({ exercise: '' })}
      list={(close) => <MovementList options={catalog} value={filters.exercise} onPick={(exercise) => { close(false); move({ exercise }); }} />} />,
  };
  const ready = history.phase === 'ready';
  const totals = history.data?.summary && (preview ? history.data.summary : sharedRowTotals(history.data, filters.exercise));
  const caption = !history.data?.summary ? t('gym.share.openingLog') : totals ? historyTotals(totals, 'kg') : t('gym.logbook.loadsIn', { unit: 'kg' });
  const rail = railFits
    ? <><div className="gym-progress-head"><h2 className="gym-section-title">{t('gym.share.progress')}</h2>{consistency && <p className="gym-consistency">{consistency}</p>}</div>
      <ProgressCards log={progressLog} readOnly unit="kg" /></>
    : <CompactCards log={progressLog} readOnly unit="kg" />;
  return <div className="gym-read-only-log">
    {share && <p className="gym-public-scope">{share.mode === 'snapshot' && share.createdAt
      ? t('gym.share.scopeThrough', { scope: logShareDescription(share), day: shareDateLabel(share.createdAt) })
      : logShareDescription(share)}</p>}
    <h1 className="gym-title">{t('gym.share.trainingLog')}</h1>
    <section className={`gym-log is-${filters.exercise ? 'folded' : 'days'}${narrow ? ' is-narrow' : ''}${railFits ? ' has-rail' : ''}`}>
      <div className="gym-log-main">
        {narrow && <div className="gym-log-chips">{controls.date}{controls.routine}{controls.movement}</div>}
        {!railFits && rail}
        <div className="gym-log-caption"><span className="gym-log-count">{caption}</span></div>
        <LogTable bands={bands} view={filters.exercise ? 'folded' : 'days'} heads={narrow ? null : controls} narrow={narrow} density={filters.density} unit="kg"
          highlight={filters.selected} foot={ready && bands.length && history.data?.next ? { state: { idle: 'more', loading: 'loading', failed: 'failed' }[history.more], onLoad: history.load } : null} />
        {ready && bands.length === 0 && <section className="gym-log-state gym-log-empty"><p>{t('gym.logbook.noMatches')}</p>
          <Button variant="secondary" size="sm" onClick={() => move({ year: null, month: null, exercise: '', routine: '' })}>{t('gym.share.clearFilters')}</Button></section>}
      </div>
      {railFits && <aside className="gym-log-rail" aria-label={t('gym.share.progress')}>{rail}</aside>}
    </section>
    {!preview && <p className="gym-public-private">{t('gym.share.coachNotShared')}</p>}
  </div>;
}
