// The one thing to train next on Home: the workout running, or the routine to train, which starts from here.

import React, { useState } from 'react';
import { Dumbbell } from 'lucide-react';
import { useReadState, useSyncReplica } from '../../platform/sync/react.js';
import { HeldRoomRow, RoomRow, UnreadRoomRow } from '../../shell/RoomRow.jsx';
import { TrainingHistory } from './domain/trainingHistory.js';
import { failureReason } from './errors.js';
import { useGymApi } from './gymRuntime.js';
import { agoLabel, NEVER_TRAINED_ALONE, ROUTINES_HREF, routineHref, WORKOUT_HREF } from './log.js';
import { useDomainRead } from './useDomainRead.js';
import { t } from './i18n/app/index.js';

export function HomeRow() {
  const api = useGymApi();
  const replica = useSyncReplica('gym');
  const readState = useReadState('gym', 'self/gym');
  const next = useDomainRead((read) => new TrainingHistory(read).nextUp());
  const [failure, setFailure] = useState(null);
  const room = { id: 'gym', name: t('gym.product.name'), icon: Dumbbell };

  const start = async (routineId) => {
    setFailure(null);
    try {
      await api.startWorkout({ routineId });
      window.location.hash = WORKOUT_HREF;
    } catch (error) { setFailure(error.sentence ?? t('gym.routines.notStarted', { reason: failureReason(error) })); }
  };
  const retry = () => {
    replica.engine.kickPull();
    next.retry();
  };

  const isUnread = next.phase === 'ready' && next.data.kind === 'unread';
  if (next.phase === 'failed' || (isUnread && readState === 'failed')) {
    return <UnreadRoomRow room={room} line={t('gym.routines.loadFailed')} onRetry={retry} />;
  }
  if (next.phase === 'loading' || isUnread) return <HeldRoomRow />;

  const { data } = next;
  if (data.kind === 'none') return <RoomRow room={room} href={ROUTINES_HREF} line={t('gym.home.start')} meta={room.name} />;
  if (data.kind === 'running') {
    return <RoomRow room={room} href={WORKOUT_HREF} line={data.name ?? t('gym.workout.untitled')} meta={t('gym.routines.inProgress')}
      action={{ label: t('gym.home.continue'), href: WORKOUT_HREF, isPrimary: true }} />;
  }
  const trained = data.lastTrainedAt === null ? NEVER_TRAINED_ALONE : t('gym.home.trained', { ago: agoLabel(data.lastTrainedAt) });
  return <RoomRow room={room} href={routineHref(data.id)} line={data.name} meta={failure === null ? trained : <span role="alert">{failure}</span>}
    action={{ label: t('gym.routines.start'), onClick: () => start(data.id) }} />;
}

export default HomeRow;
