// A room's row on Home: the room's mark in its own light, the one thing to do there as a door, and at the end either a
// chevron or the one button that does it. The room says what its row reads; Home gives it only the place.

import React, { useId } from 'react';
import { ChevronRight } from 'lucide-react';
import { Button } from '../design-system/index.js';
import { useAppearance } from './useAppearance.js';
import { t } from './i18n/app/index.js';
import './roomRow.css';

// The mark names the room to a screen reader, unless the row's own second line does. `room` is null where the row's own
// code never arrived, so nothing knows its mark.
function RoomMark({ room, isNamed }) {
  const { resolved: theme } = useAppearance();
  if (room === null) return <span className="wm-room-row-mark" />;
  const { id, name, icon: Icon } = room;
  return (
    <span className="wm-room-row-mark" data-brand={id} data-theme={theme} {...(isNamed ? { 'aria-hidden': 'true' } : { role: 'img', 'aria-label': name })}>
      <Icon size={20} aria-hidden="true" />
    </span>
  );
}

// `room` is `{ id, name, icon }`, `meta` the second line, `awaitsWords` a line somebody has yet to write, set after a
// caret, and `action` the button that stands where the chevron would: `{ label, href }` goes, `{ label, onClick }` acts,
// and the one that carries on what runs already is `isPrimary`.
export function RoomRow({ room = null, href, line, meta = null, awaitsWords = false, action = null }) {
  const { resolved: theme } = useAppearance();
  const lineId = useId();
  return (
    <li className="wm-room-row">
      <a className="wm-room-row-door" href={href}>
        <RoomMark room={room} isNamed={meta === room?.name} />
        <span className="wm-room-row-words">
          <span id={lineId} className={`wm-room-row-line${awaitsWords ? ' wm-room-row-line--quiet' : ''}`}>
            {awaitsWords && <span className="wm-room-row-caret" data-brand={room.id} data-theme={theme} aria-hidden="true" />}
            {line}
          </span>
          {meta !== null && <span className="wm-room-row-meta">{meta}</span>}
        </span>
        {action === null && <ChevronRight className="wm-room-row-chevron" size={16} aria-hidden="true" />}
      </a>
      {action !== null && (
        <Button variant={action.isPrimary ? 'primary' : 'secondary'} size="sm" href={action.href} onClick={action.onClick} describedBy={lineId}>{action.label}</Button>
      )}
    </li>
  );
}

// The room could not be read: its row alone says so, and asks again.
export function UnreadRoomRow({ room, line, onRetry }) {
  return (
    <li className="wm-room-row">
      <div className="wm-room-row-door" role="status">
        <RoomMark room={room} isNamed={false} />
        <span className="wm-room-row-words">
          <span className="wm-room-row-line wm-room-row-line--quiet">{line}</span>
        </span>
      </div>
      <Button variant="secondary" size="sm" onClick={onRetry}>{t('shell.common.retry')}</Button>
    </li>
  );
}

// The room is still being read: its row keeps its place, as high as one that is, and says nothing.
export function HeldRoomRow() {
  return <li className="wm-room-row" aria-hidden="true" />;
}
