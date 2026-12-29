import React, { useLayoutEffect, useState, useSyncExternalStore } from 'react';
import { Ellipsis } from 'lucide-react';
import { Button, Menu, Tooltip } from '../design-system/index.js';
import { t } from './i18n/app/index.js';
import './roomActions.css';

// The active room's verbs in the head it sits under, through one lease at a time as roomStatus.js publishes its status.
// An action is `{ id, label, icon, labelled, overflow, keys, popup, expanded, detail, page, onSelect }`: `label` is the room's own
// translated words, `icon` a component the head draws at 16px, and the one `labelled` action shows its words beside its
// icon. An `overflow` action is a row of the head's own ⋯, drawn last, nearest the seat. `keys` is its shortcut as
// `aria-keyshortcuts` writes it, marked on its row, or named in an icon's tooltip. `popup` ('dialog' or 'menu') says what
// it opens and `expanded` whether what it opened stands open: an icon says both and is pressed while it does, and a ⋯ is
// pressed while a row it holds stands open. A ⋯ row says its `detail` under its words, and one with a `page`, rows of
// `{ id, label, icon, checked, startsGroup }`, opens those in the list's place, whose choice its `onSelect` is handed as
// the second argument. `onSelect` is handed the control that chose it, so a room can hang a popover
// from it; from a menu row, which is gone as it runs, it is handed none. A room may hear its ⋯ open (`onOverflow`, beside
// the actions it publishes). The head knows nothing of any room.
let current = null;
let publisher = null;
let overflowHeard = null;
const listeners = new Set();

export function getRoomActions() {
  return current?.actions ?? [];
}

export function subscribeRoomActions(listener) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

const samePage = (a, b) => a === b || (Boolean(a && b) && a.length === b.length && a.every((row, index) => ['id', 'label', 'icon', 'checked', 'startsGroup']
  .every((field) => row[field] === b[index][field])));
const sameAction = (a, b) => a.id === b.id && a.label === b.label && a.icon === b.icon && a.labelled === b.labelled
  && a.overflow === b.overflow && a.keys === b.keys && a.popup === b.popup && a.expanded === b.expanded && a.detail === b.detail
  && samePage(a.page, b.page) && a.onSelect === b.onSelect;

export function registerRoomActions() {
  const lease = {};
  publisher = lease;
  overflowHeard = null;
  current = Object.freeze({ actions: Object.freeze([]) });
  for (const listener of listeners) listener();
  return {
    publish(actions, { onOverflow = null } = {}) {
      if (publisher !== lease) return;
      overflowHeard = onOverflow;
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
      overflowHeard = null;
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

// The head's control for the action `id` takes focus: the action's own icon or button where the head shows one, else the ⋯
// that holds it, so a room hands focus back to whichever opened what it closes. It answers whether a control took it.
export function focusRoomAction(id) {
  const shown = (selector) => [...document.querySelectorAll(selector)].find((control) => control.getClientRects().length > 0);
  const action = CSS.escape(id);
  const control = shown(`button[data-room-action="${action}"], [data-room-action="${action}"] button`) ?? shown('[data-room-actions-more]');
  control?.focus({ preventScroll: true });
  return Boolean(control);
}

// The room's verbs as a head draws them before its seat, the shell's or a room's own: each an icon with its words and its key
// as a tooltip, the labelled one a button with its words, then one ⋯ whose rows are the overflow ones and their key marks.
// Under 760 the same ⋯ holds them all: the head's verbs, the one drawn nearest the seat first, then a hairline and the
// overflow. A pressed icon's tooltip steps aside until the pointer or focus leaves it, or, for an icon that says whether
// what it opened stands (`expanded`), just while that stands, so what the press opens stands clear.
export function RoomActions({ actions }) {
  const [pressed, setPressed] = useState(null);
  const more = t('shell.chrome.roomActions');
  const verbs = actions.filter((action) => !action.overflow);
  const overflow = actions.filter((action) => action.overflow);
  const glyph = (ActionIcon) => <ActionIcon size={16} aria-hidden="true" />;
  const heard = () => overflowHeard?.();
  const row = ({ id, label, icon, detail, page, onSelect }) => ({
    id, label, icon: glyph(icon), detail, run: () => onSelect(null),
    page: page?.map((choice) => ({ ...choice, icon: glyph(choice.icon), run: () => onSelect(null, choice.id) })),
  });
  // A ⋯ is pressed while a row it holds stands open, and says nothing of it where none of its rows can.
  const openerOf = (held) => ({ open, ...wiring }) => (
    <Tooltip label={more} side="bottom" disabled={open}>
      <button type="button" className="wm-head-action" data-room-actions-more="" {...wiring}
        aria-pressed={held.some((action) => action.expanded !== undefined) ? held.some((action) => action.expanded) : undefined}>{glyph(Ellipsis)}</button>
    </Tooltip>
  );
  return (
    <div className="wm-head-actions">
      <div className="wm-head-actions-wide">
        {verbs.map(({ id, label, icon, labelled, keys, popup, expanded, onSelect }) => (labelled
          ? <span key={id} className="wm-head-labelled" data-room-action={id}>
            <Button variant="secondary" size="sm" icon={glyph(icon)} onClick={(event) => onSelect(event.currentTarget)}>{label}</Button>
          </span>
          : <Tooltip key={id} label={label} keys={keys} side="bottom" disabled={expanded === undefined ? pressed === id : expanded}>
            <button type="button" className="wm-head-action" aria-label={label} aria-keyshortcuts={keys} aria-haspopup={popup} aria-expanded={expanded}
              data-room-action={id} onClick={(event) => { setPressed(id); onSelect(event.currentTarget); }}
              onMouseLeave={() => setPressed(null)} onBlur={() => setPressed(null)}>{glyph(icon)}</button>
          </Tooltip>))}
        {overflow.length > 0 && <Menu label={more} items={overflow.map((action) => ({ ...row(action), keys: action.keys }))} opener={openerOf(overflow)}
          onOpen={heard} />}
      </div>
      <div className="wm-head-actions-narrow">
        <Menu label={more} opener={openerOf(actions)} onOpen={heard} items={[
          ...[...verbs].reverse().map(row),
          ...overflow.map((action, index) => ({ ...row(action), startsGroup: index === 0 })),
        ]} />
      </div>
    </div>
  );
}
