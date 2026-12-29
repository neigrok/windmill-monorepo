// Today's page on Home: begun or not, never what it says.

import React from 'react';
import { BookOpen } from 'lucide-react';
import { useReadState } from '../../platform/sync/react.js';
import { HeldRoomRow, RoomRow } from '../../shell/RoomRow.jsx';
import { SCOPE } from './pages.js';
import { usePages } from './usePages.js';
import { t } from './i18n/app/index.js';

export function HomeRow() {
  const { isBegun, history, loading } = usePages();
  const readState = useReadState('journal', SCOPE);
  const room = { id: 'journal', name: t('journal.product.name'), icon: BookOpen };

  if (isBegun) return <RoomRow room={room} href="#/journal" line={t('journal.home.keep')} meta={t('journal.home.today')} />;
  if (loading || readState === 'loading') return <HeldRoomRow />;
  // Out of reach, the page may stand begun on another device; it still opens here, and keeps what is written.
  if (readState === 'failed') return <RoomRow room={room} href="#/journal" line={t('journal.home.today')} meta={room.name} />;
  return <RoomRow room={room} href="#/journal" line={t('journal.home.start')} meta={history.length > 0 ? t('journal.home.today') : room.name} awaitsWords />;
}

export default HomeRow;
