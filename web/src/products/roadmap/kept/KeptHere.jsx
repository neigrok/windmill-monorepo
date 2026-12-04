// §6 Kept on this browser beside every room (flows 49 and 56): roadmap's notices read through the engine in every scope,
// the records the carry-over set aside in the replica's ledger (§8.2), and the parts of each refused carry's notice a
// ledger keeps (`ReadKeptNotice`), offered as the account menu's row while the list holds anything, and the list itself
// while the person has it open. Each change that cannot land is told to the intake once (`toldNotices.js`), and each
// sign-in that left work on this browser is told to the person once, by a toast whose View opens the list at it. A
// notice no rule of §6 lists is a failure, reported once by its code, `other` where the code is not one a refusal names.
// A refusal the carry-over settles is its own (`CarriedRefusals`): neither listed nor reported.

import React, { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { ErrorBoundary } from '../../../design-system';
import { useAccountRowOffer } from '../../../shell/ProductSessions.jsx';
import { useSyncEngine, useSyncNotices } from '../../../platform/sync/react.js';
import { ActionRunner, EngineReplica } from '../../../platform/domain-kit/runner.js';
import { FixedZone } from '../../../platform/domain-kit/time.js';
import { track } from '../../../telemetry/beacon.js';
import { countBucket } from '../../../telemetry/countBucket.js';
import { reportRoadmapFailure } from '../reportFailure.js';
import { t } from '../i18n/index.js';
import { CarriedRefusals, carriedKept } from '../domain/carry.js';
import { CarryLedger } from '../domain/carryLedger.js';
import { RoadmapScopes } from '../domain/roadmapRules.js';
import { ReadKeptNotice, RoadmapNames, keptChanges } from './KeptChanges.js';
import { KeptList, KeptToast, listed } from './KeptList.jsx';
import { untoldNotices } from './toldNotices.js';

const NOTHING_KEPT = Object.freeze({ kept: [], unexpected: [] });
// A refusal code as the registry spells one; any other is reported as `other`.
const REFUSAL_CODE = /^[a-z][a-z0-9-]{0,63}$/;
const reportedCodes = new Set();
const NO_ENGINE = () => () => {};

// The carry-over's ledgers, as the active replica's device rows hold them, read again after each of the engine's writes:
// the same rows while they say the same.
function useCarryLedgers(engine) {
  const revision = useSyncExternalStore(engine?.observeEngine ?? NO_ENGINE, () => engine?.getSnapshot()?.revision ?? -1, () => -1);
  const said = useMemo(() => (engine ? JSON.stringify(Object.fromEntries(Object.entries(engine.readMetadata(RoadmapScopes.account).devices)
    .filter(([key]) => CarryLedger.isLedger(key)))) : '{}'), [engine, revision]);
  return useMemo(() => JSON.parse(said), [said]);
}

// The parts of each notice a carry ledger keeps unsettled, read through the engine's act path, again whenever the notices
// or the ledgers change and whenever `fresh` asks; none while there is no such notice. `ready` says the parts are those
// of the notices kept now, so nothing is told of a notice before its parts are read.
function useKeptParts(engine, notices, ledgers, fresh) {
  const runner = useMemo(() => (engine ? new ActionRunner(new EngineReplica(engine), engine.registry, new FixedZone(0)) : null), [engine]);
  const kept = useMemo(() => {
    const unsettled = new Set(Object.values(ledgers).map((row) => CarryLedger.of(row).refusal).filter((refusal) => refusal !== null && !refusal.settles)
      .map((refusal) => refusal.notice));
    return notices.filter((notice) => unsettled.has(notice.id));
  }, [notices, ledgers]);
  const key = kept.map((notice) => notice.id).join('\n');
  const [read, setRead] = useState({ key: '', parts: [] });
  useEffect(() => {
    if (runner === null || kept.length === 0) {
      setRead({ key, parts: [] });
      return undefined;
    }
    let current = true;
    Promise.all(kept.map((notice) => runner.runAct(new ReadKeptNotice(notice))))
      .then((outcomes) => { if (current) setRead({ key, parts: outcomes.flatMap((outcome) => (outcome.kind === 'unchanged' ? outcome.result : [])) }); })
      .catch((error) => reportRoadmapFailure('roadmap-kept-read', error));
    return () => { current = false; };
  }, [runner, kept, ledgers, fresh]);
  return { runner, kept, parts: read.key === key ? read.parts : [], ready: read.key === key };
}

export function KeptHere() {
  const engine = useSyncEngine();
  const { notices: held } = useSyncNotices('roadmap');
  const [opened, setOpened] = useState(0);
  const [open, setOpen] = useState(null);
  const [toast, setToast] = useState(null);
  const [fresh, setFresh] = useState(0);
  const ledgers = useCarryLedgers(engine);
  const carried = useMemo(() => carriedKept(ledgers), [ledgers]);
  const { runner, kept, parts, ready } = useKeptParts(engine, held, ledgers, fresh);
  const notices = useMemo(() => {
    const settling = CarriedRefusals.of(ledgers);
    return held.filter((notice) => !settling.settles(notice));
  }, [held, ledgers]);
  const read = useMemo(() => engine ? keptChanges(notices, engine.registry, RoadmapNames.NONE, carried) : NOTHING_KEPT, [engine, notices, carried]);
  const shown = listed(read.kept).length + parts.length;
  const counted = useRef(shown);
  counted.current = shown;

  useEffect(() => {
    if (!engine || !ready) return;
    const told = [...new Set(parts.map((part) => part.notice.id))];
    const untold = new Set(untoldNotices([...notices.map((notice) => notice.id), ...read.kept.filter((change) => change.carriedFrom !== null).map((change) => change.id), ...told]));
    for (const change of read.kept) if (untold.has(change.id)) track('roadmap_write_cannot_land', { reason: change.reason });
    for (const { id, code } of read.unexpected) {
      const tag = REFUSAL_CODE.test(code) ? code : 'other';
      if (!untold.has(id) || reportedCodes.has(tag)) continue;
      reportedCodes.add(tag);
      reportRoadmapFailure('roadmap-kept-unexpected', new Error('A notice no rule of the list lists'), { code: tag });
    }
    const left = parts.find((part) => untold.has(part.notice.id));
    if (left) {
      track('roadmap_kept', { step: 'told' });
      setToast({ key: `told:${left.notice.id}`, tone: 'info', message: t('roadmap.kept.told'), action: 'view', at: left.id });
    }
  }, [engine, ready, notices, read, parts]);

  const openList = useCallback((at = null) => {
    track('roadmap_kept', { step: 'open', count: countBucket(counted.current) });
    setOpened((count) => count + 1);
    setFresh((count) => count + 1);
    setToast(null);
    setOpen({ at });
  }, []);
  const close = useCallback(() => setOpen(null), []);
  const row = useMemo(() => shown > 0 ? { label: t('roadmap.kept.name'), count: shown, onSelect: () => openList() } : null, [shown, openList]);
  useAccountRowOffer(row);
  const view = useCallback((at) => {
    track('roadmap_kept', { step: 'view' });
    setToast(null);
    openList(at);
  }, [openList]);

  return (
    <>
      {open && engine && (
        <ErrorBoundary key={opened} fallback={null} onCrash={(error) => { reportRoadmapFailure('roadmap-kept', error); close(); }}>
          <KeptList engine={engine} runner={runner} notices={notices} carried={carried} parts={parts} kept={kept} at={open.at}
            onClose={close} onToast={setToast} onStale={() => setFresh((count) => count + 1)} />
        </ErrorBoundary>
      )}
      {toast && <KeptToast toast={toast} listOpen={open !== null} onView={view} onOpen={() => { setToast(null); close(); }} onClose={() => setToast(null)} />}
    </>
  );
}
