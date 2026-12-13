import { useEffect, useMemo, useRef, useSyncExternalStore } from 'react';
import { confirmDeviceOwner } from '../persistence/LocalTreeRegistry.js';
import { useSyncSession } from '../../../platform/sync/react.js';

// Who holds this room, as the shell's account says: the device owner it confirms, and a sign-in on a roadmap that loaded as
// someone else's, which loads it again since it may be theirs. The engine reconnects at a sign-in or a sign-out, and its
// lineage rule takes what the device holds at sign-in.
export function useRoomAuthority({ status, account, knownReaderRef }) {
  const prevAuthRef = useRef(status);

  // Account authority comes from the shell; a lapse retains this document's device owner.
  useEffect(() => { if (account) confirmDeviceOwner(account.id); }, [account]);

  useEffect(() => {
    const prev = prevAuthRef.current;
    prevAuthRef.current = status;
    if (prev === 'ghost' && status === 'signed-in' && knownReaderRef.current) window.location.reload();
  }, [status]);
}

const quiet = () => () => {};

// Who holds the room as its owner, and where (`place`); null for anyone else. The room goes into trees, attaches them and
// says where it acts for its holder alone. The engine's binding says: the owner's roadmap in the browser's anon replica is
// held by whoever is at the device until a sign-in's lineage rule takes it to an account, and one in a replica bound to
// the account is the account's, offline too, as its copy is.
export function useRoomHolder({ owner, account }) {
  // Whether the replica the engine holds active is bound to an account, read again only as that answer changes, so the
  // room does not draw again at every publication of the engine.
  const session = useSyncSession('roadmap');
  const { engine, ready } = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const active = ready ? engine : null;
  const bound = useSyncExternalStore(active?.observeEngine ?? quiet, () => active?.getSnapshot().state === 'bound');
  const accountId = owner ? account?.id ?? null : null;
  return useMemo(() => {
    if (!owner) return null;
    return bound ? { place: 'account', account: accountId } : { place: 'device' };
  }, [owner, bound, accountId]);
}
