import React, { useLayoutEffect, useState, useSyncExternalStore } from 'react';
import { Ellipsis } from 'lucide-react';
import { Button, Menu, Tooltip } from '../design-system/index.js';
import { t } from './i18n/app/index.js';
import './roomActions.css';

// The active room's verbs in the head it sits under, through one lease at a time as roomStatus.js publishes its status.
// An action is `{ id, label, icon, labelled, overflow, keys, onSelect }`: `label` is the room's own translated words, `icon`
// a component the head draws at 16px, and the one `labelled` action shows its words beside its icon. An `overflow` action
// is a row of the head's own ⋯, drawn last, nearest the seat, with `keys`, its shortcut as `aria-keyshortcuts` writes it.
// `onSelect` is handed the control that chose it, so a room can hang a popover from it; from a menu row, which is gone as
// it runs, it is handed none. The head knows nothing of any room.
let current = null;
let publisher = null;
const listeners = new Set();

export function getRoomActions() {
  return current?.actions ?? [];
}

export function subscribeRoomActions(listener) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

const sameAction = (a, b) => a.id === b.id && a.label === b.label && a.icon === b.icon && a.labelled === b.labelled
  && a.overflow === b.overflow && a.keys === b.keys && a.onSelect === b.onSelect;

export function registerRoomActions() {
  const lease = {};
  publisher = lease;
  current = Object.freeze({ actions: Object.freeze([]) });
  for (const listener of listeners) listener();
  return {
    publish(actions) {
      if (publisher !== lease) return;
      const next = Object.freeze((actions ?? []).map((action) => Object.freeze({
        ...action, labelled: Boolean(action.labelled), overflow: Boolean(action.overflow),
      })));
      const previous = current.actions;
      if (previous.length === next.length && previous.every((action, index) => sameAction(action, next[index]))) return;
      current = Object.freeze({ actions: next });
      for (const listener of listeners) listener();
    },
    release() {
      if (publisher !== lease) return;
      publisher = null;
      current = null;
      for (const listener of listeners) listener();
    },
  };
}

const getPublication = () => current;
const serverPublication = () => null;

export function useRoomActions() {
  const publication = useSyncExternalStore(subscribeRoomActions, getPublication, serverPublication);
  const [, redraw] = useState(0);
  useLayoutEffect(() => {
    if (publication !== getPublication()) redraw((version) => version + 1);
  }, [publication]);
  return publication?.actions ?? [];
}

// The room's verbs as a head draws them before its seat, the shell's or a room's own: each an icon with its words as a
// tooltip, the labelled one a button with its words, then one ⋯ whose rows are the overflow ones and their key marks.
// Under 760 one ⋯ holds them all: the head's verbs, the one drawn nearest the seat first, then a hairline and the overflow.
export function RoomActions({ actions }) {
  const more = t('shell.chrome.roomActions');
  const verbs = actions.filter((action) => !action.overflow);
  const overflow = actions.filter((action) => action.overflow);
  const row = ({ id, label, icon: ActionIcon, onSelect }) => ({ id, label, icon: <ActionIcon size={16} aria-hidden="true" />, run: () => onSelect(null) });
  return (
    <div className="wm-head-actions">
      <div className="wm-head-actions-wide">
        {verbs.map(({ id, label, icon: ActionIcon, labelled, onSelect }) => (labelled
          ? <Button key={id} variant="secondary" size="sm" icon={<ActionIcon size={16} aria-hidden="true" />} onClick={(event) => onSelect(event.currentTarget)}>{label}</Button>
          : <Tooltip key={id} label={label} side="bottom">
            <button type="button" className="wm-head-action" aria-label={label} onClick={(event) => onSelect(event.currentTarget)}><ActionIcon size={16} aria-hidden="true" /></button>
          </Tooltip>))}
        {overflow.length > 0 && (
          <Menu label={more} items={overflow.map((action) => ({ ...row(action), keys: action.keys }))} opener={({ open, ...wiring }) => (
            <Tooltip label={more} side="bottom" disabled={open}>
              <button type="button" className="wm-head-action" {...wiring}><Ellipsis size={16} aria-hidden="true" /></button>
            </Tooltip>
          )} />
        )}
      </div>
      <div className="wm-head-actions-narrow">
        <Menu label={more} items={[
          ...[...verbs].reverse().map(row),
          ...overflow.map((action, index) => ({ ...row(action), startsGroup: index === 0 })),
        ]} />
      </div>
    </div>
  );
}
