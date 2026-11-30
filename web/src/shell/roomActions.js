import { useLayoutEffect, useState, useSyncExternalStore } from 'react';

// The active room's verbs in the head it sits under, through one lease at a time as roomStatus.js publishes its status.
// An action is `{ id, label, icon, labelled, onSelect }`: `label` is the room's own translated words, `icon` a component the
// head draws at 16px, and the one `labelled` action shows its words beside its icon. The head knows nothing of any room.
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

const sameAction = (a, b) => a.id === b.id && a.label === b.label && a.icon === b.icon && a.labelled === b.labelled && a.onSelect === b.onSelect;

export function registerRoomActions() {
  const lease = {};
  publisher = lease;
  current = Object.freeze({ actions: Object.freeze([]) });
  for (const listener of listeners) listener();
  return {
    publish(actions) {
      if (publisher !== lease) return;
      const next = Object.freeze((actions ?? []).map((action) => Object.freeze({ ...action, labelled: Boolean(action.labelled) })));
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
