import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { confirmDeviceOwner } from '../persistence/LocalTreeRegistry.js';
import { syncSession } from '../../../platform/sync/session.js';

// Who holds this room: the session's lapse, and the holder the room acts for. Signing in on a roadmap that loaded as
// someone else's loads it again: it may be theirs. The engine reconnects at a sign-in or a sign-out, and its lineage rule
// takes what the device holds at sign-in. `lapse` is told when a read was refused for want of a session: the account is
// asked again, and a sign-out that follows is the session's lapse, not the person's choice.
export function useRoomAuthority({ status, account, refresh, knownReaderRef }) {
  const [lapsed, setLapsed] = useState(false);
  const prevAuthRef = useRef(status);
  const suspectRef = useRef(false);

  // Account authority comes from the shell; a lapse retains this document's device owner.
  useEffect(() => { if (account) confirmDeviceOwner(account.id); }, [account]);

  useEffect(() => {
    const prev = prevAuthRef.current;
    prevAuthRef.current = status;
    if (prev === status) return;
    if (status === 'signed-in') {
      if (prev === 'ghost' && knownReaderRef.current) { window.location.reload(); return; }
      setLapsed(false);
    }
    if (prev === 'signed-in' && suspectRef.current) {
      suspectRef.current = false;
      setLapsed(true);
    }
  }, [status]);

  const lapse = useCallback(() => {
    if (suspectRef.current) return;
    suspectRef.current = true;
    refresh().then((me) => {
      const stillSignedIn = me !== undefined ? !!me : prevAuthRef.current === 'signed-in';
      if (stillSignedIn) suspectRef.current = false;
    });
  }, [refresh]);

  return { lapsed, lapse };
}

const quiet = () => () => {};

// Who holds the room as its owner, and where (`place`); null for anyone else. The room goes into trees, attaches them and
// says where it acts for its holder alone. The engine's binding says: the owner's roadmap in the browser's anon replica is
// held by whoever is at the device until a sign-in's lineage rule takes it to an account, and one in a replica bound to
// the account is the account's, offline too, as its copy is.
export function useRoomHolder({ owner, account }) {
  // Whether the replica the engine holds active is bound to an account, read again only as that answer changes, so the
  // room does not draw again at every publication of the engine.
  const { engine, ready } = useSyncExternalStore(syncSession.subscribe, syncSession.getSnapshot);
  const active = ready ? engine : null;
  const bound = useSyncExternalStore(active?.observeEngine ?? quiet, () => active?.getSnapshot().state === 'bound');
  const accountId = owner ? account?.id ?? null : null;
  return useMemo(() => {
    if (!owner) return null;
    return bound ? { place: 'account', account: accountId } : { place: 'device' };
  }, [owner, bound, accountId]);
}
