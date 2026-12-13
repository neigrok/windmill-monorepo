// Coach as the roadmap room shows it: one conversation in the frame the window gives it. Docked, it is the panel beside
// the room and its Shell (board 07.1), which lay out in the width left; narrower, a bottom sheet over the room; in the
// phone band, a page over it (08.1). The sheet and the page stand inside the room, under its band, so a receipt's Undo is
// in reach over them; what they cover is inert, and Tab stays in the frame and the band. History and What Coach Read
// take the conversation's place in the same frame, and focus goes with them.

import React, { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { createPortal } from 'react-dom';
import { ChevronLeft, Clock, PanelRightClose, X } from 'lucide-react';
import { ErrorBoundary } from '../../../design-system';
import { wrapTab } from '../../../design-system/feedback/dialogFocus.js';
import { Id } from '../../../platform/domain-kit/entities.js';
import { useSyncRecords } from '../../../platform/sync/react.js';
import { track } from '../../../telemetry/beacon.js';
import { CoachPicture, CoachPictureRow, CoachThread, Conversation as ConversationRecords } from '../domain/conversation.js';
import { RoadmapScopes } from '../domain/roadmapRules.js';
import { CoachHistory, turnsStillWritten } from '../domain/turnRecords.js';
import { t } from '../i18n/index.js';
import { reportRoadmapFailure } from '../reportFailure.js';
import { Conversation } from './Conversation.jsx';
import { History } from './History.jsx';
import { WhatCoachRead } from './WhatCoachRead.jsx';
import './coach.css';

const connection = {
  subscribe: (listener) => {
    window.addEventListener('online', listener);
    window.addEventListener('offline', listener);
    return () => {
      window.removeEventListener('online', listener);
      window.removeEventListener('offline', listener);
    };
  },
  online: () => navigator.onLine !== false,
};

// `coach` is `useRoomCoach`'s, null where the room has none. `proposals({ proposals, titleOf })` is the slot a Coach
// message's proposals stand in, after its answer: `proposals` each `{ proposal, state }` as the device shows it,
// `titleOf(treeId)` a roadmap's title.
export function RoomCoach({ coach, proposals }) {
  if (!coach?.open) return null;
  return (
    <ErrorBoundary fallback={null} onCrash={(error) => {
      reportRoadmapFailure('roadmap-coach-screen', error);
      coach.close();
    }}>
      <CoachFrame coach={coach} proposals={proposals} />
    </ErrorBoundary>
  );
}

function CoachFrame({ coach, proposals }) {
  const { turns, frame, chat, tree } = coach;
  const snapshot = useSyncExternalStore(turns.listen, turns.getSnapshot);
  const online = useSyncExternalStore(connection.subscribe, connection.online, () => true);
  const records = useSyncRecords('roadmap', RoadmapScopes.account);
  // What stands in the frame: the conversation, History, or What Coach Read of one answer.
  const [view, setView] = useState({ name: 'chat' });
  const [only, setOnly] = useState(null);
  const [roadmaps, setRoadmaps] = useState([]);

  // Coach starts for the seat in hand, and again for each seat that replaces it while it shows.
  useEffect(() => { turns.start(); }, [turns, snapshot.seat]);
  useEffect(() => {
    let showing = true;
    Promise.resolve(coach.listTrees?.() ?? []).then((rows) => { if (showing) setRoadmaps(rows); }, () => {});
    return () => { showing = false; };
  }, [coach.listTrees, snapshot.seat]);

  const shown = useMemo(() => (chat.thread === null ? null : turns.drawn((reader) => {
    const conversation = ConversationRecords.read(reader, new Id(chat.thread, CoachThread));
    if (conversation === null) return null;
    return {
      conversation,
      writing: new Set(turnsStillWritten(reader).map(({ message }) => message.id.record)),
      pictures: new Map(conversation.messages.flatMap((message) => message.pictures.map((picture) => (
        [picture.id, CoachPictureRow.decode(picture.id, reader.device(CoachPicture.rowKey(picture.id)))])))),
    };
  })), [turns, chat.thread, records, snapshot.seat, snapshot.turn]);
  const history = useMemo(() => (view.name === 'history' ? turns.drawn((reader) => CoachHistory.read(reader, coach.treeId)) : null),
    [turns, view.name, coach.treeId, records, snapshot.seat]);

  // A conversation the device draws no more, its own turn taken back among the ways, leaves the frame to a fresh chat.
  const gone = chat.thread !== null && shown === null;
  useEffect(() => { if (gone) coach.show(null); }, [gone]);

  const titleOf = (treeId) => (treeId === coach.treeId ? tree.title : roadmaps.find((row) => row.id === treeId)?.title)?.trim() || t('roadmap.common.untitled');
  const labelOf = (treeId, stepId) => (treeId === coach.treeId ? tree.nodesById.get(stepId)?.label.trim() || null : null);
  const aboutOf = ({ treeId, stepId }) => {
    if (treeId === null) return t('roadmap.coach.allRoadmaps');
    const label = stepId === null ? null : labelOf(treeId, stepId);
    return label === null ? titleOf(treeId) : t('roadmap.coach.aboutStep', { step: label });
  };
  // A fresh chat is about the room's roadmap, and about a step only where the room holds it: an address naming any
  // other asks about the roadmap.
  const about = shown ? { treeId: shown.conversation.thread.treeId, stepId: shown.conversation.thread.stepId }
    : { treeId: coach.treeId, stepId: tree.nodesById.has(chat.stepId) ? chat.stepId : null };
  const reader = about.treeId === coach.treeId && !coach.owner;
  const scope = !online ? t('roadmap.coach.scopeOffline', { about: aboutOf(about) })
    : reader ? t('roadmap.coach.scopeReadOnly', { about: aboutOf(about) }) : aboutOf(about);
  const answer = view.name === 'read' ? shown?.conversation.messages.find((message) => message.id.record === view.message) ?? null : null;
  const toChat = () => setView({ name: 'chat' });
  const page = frame === 'page';
  const nested = view.name !== 'chat';
  const tool = page ? 18 : 16;

  // Focus goes into the view that took the conversation's place, on its Back; the conversation takes it to its field.
  const back = useRef(null);
  useEffect(() => { if (nested) back.current?.focus({ preventScroll: true }); }, [view.name]);

  return (
    <Frame coach={coach}>
      <header className="st-coach-head">
        {(page || nested) && (
          <button ref={back} type="button" className="st-coach-tool st-coach-tool--plain" aria-label={t('roadmap.common.back')} onClick={nested ? toChat : coach.close}>
            <ChevronLeft size={tool} strokeWidth={2} aria-hidden />
          </button>
        )}
        <div className="st-coach-names">
          <h2 className="st-coach-title">{view.name === 'history' ? t('roadmap.coach.history.title') : view.name === 'read' ? t('roadmap.coach.read.title') : t('roadmap.coach.title')}</h2>
          {view.name === 'history' ? (
            <select className="st-coach-filter" aria-label={t('roadmap.coach.history.filter')} value={only ?? ''} onChange={(event) => setOnly(event.target.value || null)}>
              <option value="">{t('roadmap.coach.history.everyRoadmap')}</option>
              {[{ id: coach.treeId }, ...roadmaps.filter((row) => row.id !== coach.treeId)].map((row) => <option key={row.id} value={row.id}>{titleOf(row.id)}</option>)}
            </select>
          ) : <p className="st-coach-scope">{scope}</p>}
        </div>
        {!nested && (
          <button type="button" className="st-coach-tool" aria-label={t('roadmap.coach.history.title')} onClick={() => {
            setView({ name: 'history' });
            track('roadmap_coach_history_opened');
          }}>
            <Clock size={tool} strokeWidth={2} aria-hidden />
          </button>
        )}
        {/* Docked, the panel closes as a panel does, so the window keeps one ×: the step's. */}
        {frame === 'docked' && (
          <button type="button" className="st-coach-tool" aria-label={t('roadmap.coach.close')} onClick={coach.close}>
            <PanelRightClose size={tool} strokeWidth={2} aria-hidden />
          </button>
        )}
        {frame === 'sheet' && (
          <button type="button" className="st-coach-tool" aria-label={t('roadmap.common.close')} onClick={coach.close}>
            <X size={tool} strokeWidth={2} aria-hidden />
          </button>
        )}
      </header>
      {view.name === 'history' && history && (
        <History coach={coach} history={history} only={only} aboutOf={aboutOf} titleOf={titleOf} onOpen={(thread) => {
          coach.show(thread);
          toChat();
        }} />
      )}
      {answer && <WhatCoachRead calls={answer.calls ?? []} titleOf={titleOf} labelOf={labelOf} />}
      {view.name === 'chat' && (
        <Conversation coach={coach} snapshot={snapshot} shown={shown} about={about} title={titleOf(about.treeId)} titleOf={titleOf} proposals={proposals}
          onRead={(message) => {
            setView({ name: 'read', message });
            track('roadmap_coach_read_opened');
          }} />
      )}
    </Frame>
  );
}

// The frame the window gives Coach. Esc closes it. The docked panel is drawn in the room's Shell, beside its head and the
// room; a sheet or a page inside the room, over everything of it but its band, and what it covers takes no key or pointer
// while it stands: Tab goes round the frame and the band, as it goes round the room's other sheets.
function Frame({ coach, children }) {
  const { frame } = coach;
  const root = coach.rootRef.current;
  const label = t('roadmap.coach.title');
  const onKeyDown = (event) => {
    if (event.key !== 'Escape' || event.defaultPrevented || event.nativeEvent.isComposing) return;
    event.preventDefault();
    coach.close();
  };
  useLayoutEffect(() => {
    if (frame === 'docked') return undefined;
    const beneath = [...root.children].filter((layer) => !layer.matches('.st-coach-layer, .st-graph-toast') && !layer.inert);
    for (const layer of beneath) layer.inert = true;
    const round = (event) => { if (!event.target.closest('dialog')) wrapTab(event, root); };
    root.addEventListener('keydown', round);
    return () => {
      for (const layer of beneath) layer.inert = false;
      root.removeEventListener('keydown', round);
    };
  }, [frame, root]);

  if (frame === 'docked') {
    return createPortal(<aside className="st-coach st-coach--docked" aria-label={label} onKeyDown={onKeyDown}>{children}</aside>,
      root.closest('.wm-shell') ?? document.body);
  }
  return createPortal(
    <div className={`st-coach-layer st-coach-layer--${frame}`}>
      {frame === 'sheet' && <div className="st-coach-scrim" aria-hidden onClick={coach.close} />}
      {frame === 'sheet'
        ? <section className="st-coach st-coach--sheet" role="dialog" aria-modal="true" aria-label={label} onKeyDown={onKeyDown}>{children}</section>
        : <section className="st-coach st-coach--page" aria-label={label} onKeyDown={onKeyDown}>{children}</section>}
    </div>,
    root,
  );
}
