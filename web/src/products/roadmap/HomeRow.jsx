// The one thing to do next on Home: the first step in Up next, on the person's roadmap that changed last.

import React, { useEffect, useState } from 'react';
import { Route } from 'lucide-react';
import { FORMAT_LOCALE } from '../../platform/i18n/index.js';
import { useSyncReplica, useSyncSession } from '../../platform/sync/react.js';
import { HeldRoomRow, RoomRow, UnreadRoomRow } from '../../shell/RoomRow.jsx';
import { reportRoadmapFailure } from './reportFailure.js';
import { hashWithStep } from './step/stepAddress.js';
import { t } from './i18n/app/index.js';

// What to do next as the device's copy says it (`RoadmapAccount.nextUp`), and again as the copy changes; null until the copy
// can say what each roadmap is. A copy that cannot, within the reading's bound, answers `unread`, and is heard once it can.
// The reading loads with the row's first use, so the row carries none of the room's modules.
function useNextUp() {
  const session = useSyncSession('roadmap');
  const replica = useSyncReplica('roadmap');
  const [next, setNext] = useState(null);
  const [asked, setAsked] = useState(0);
  useEffect(() => {
    setNext(null);
    if (replica === null) return undefined;
    const wanted = new AbortController();
    let reading = null;
    const unread = () => setNext({ kind: 'unread' });
    import('./room/ReplicaReading.js').then(({ ReplicaReading }) => {
      if (wanted.signal.aborted) return undefined;
      reading = new ReplicaReading({ treeId: null, session });
      return reading.followRoadmaps({ signal: wanted.signal, onList: () => setNext(reading.nextUp()), onUnread: unread });
    }).catch((error) => {
      if (wanted.signal.aborted) return;
      reportRoadmapFailure('roadmap-home', error);
      unread();
    });
    return () => {
      wanted.abort();
      reading?.close();
    };
  }, [session, replica, asked]);
  const retry = () => {
    replica.engine.kickPull();
    setAsked((count) => count + 1);
  };
  return { next, retry };
}

export function HomeRow() {
  const { next, retry } = useNextUp();
  const room = { id: 'roadmap', name: t('roadmap.product.name'), icon: Route };

  if (next === null) return <HeldRoomRow />;
  if (next.kind === 'unread') return <UnreadRoomRow room={room} line={t('roadmap.recovery.failed')} onRetry={retry} />;
  if (next.kind === 'none') return <RoomRow room={room} href="#/app/start" line={t('roadmap.home.start')} meta={room.name} />;

  const { counts } = next;
  const href = `#/app/${next.tree}`;
  const title = next.title.trim() || t('roadmap.common.untitled');
  if (next.kind === 'stepless') return <RoomRow room={room} href={href} line={title} meta={room.name} />;

  const number = new Intl.NumberFormat(FORMAT_LOCALE);
  if (next.kind === 'complete') {
    return <RoomRow room={room} href={href} line={t('roadmap.complete.title', { total: counts.total, totalShown: number.format(counts.total) })} meta={title} />;
  }
  const tally = t('roadmap.step.subtaskTally', { done: number.format(counts.done), total: number.format(counts.total) });
  return <RoomRow room={room} href={hashWithStep(href, next.step.id)} line={next.step.label || t('roadmap.step.untitled')} meta={`${title} · ${tally}`} />;
}

export default HomeRow;
