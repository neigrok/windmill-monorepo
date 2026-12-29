import { createContext, useContext, useMemo, useSyncExternalStore } from 'react';
import { UNOPENED_SESSION } from './session.js';

const EMPTY = Object.freeze({ replica: null, drawn: [], stored: [], pending: [], outbox: { held: 0, ready: 0, sent: 0, acked: 0 },
  loaded: false, notices: [], undoOffers: [], firstPullComplete: false });
const NO_NOTICES = Object.freeze({ replica: null, notices: Object.freeze([]) });
const boot = { subscribe: () => () => {}, getSnapshot: () => null };
const idle = { subscribe: () => () => {}, getSnapshot: () => EMPTY };
const quiet = { subscribe: () => () => {}, getSnapshot: () => NO_NOTICES };
// The session of a room rendered with no replicas above it: never opened, so it draws nothing.
const CLOSED = Object.freeze({ subscribe: () => () => {}, getSnapshot: () => UNOPENED_SESSION });

// The device's replicas (`SyncReplicas`) the rooms below reach their product's replica through, which the auth provider
// that opens them provides.
export const SyncReplicasContext = createContext(null);

// The session of the replica `product` syncs through, to hand to what takes one as a collaborator; the closed session
// while no replicas are provided.
export function useSyncSession(product) {
  const replicas = useContext(SyncReplicasContext);
  return replicas?.of(product) ?? CLOSED;
}

function useSession(product) {
  const session = useSyncSession(product);
  return useSyncExternalStore(session.subscribe, session.getSnapshot, session.getSnapshot);
}

// The replica of `product` the open engine holds, as this tab draws it: `{ engine, state, account, binding }`, `state`
// being `bound` (its session paused or not) or `anon`, and `binding` the engine's, which a re-identify keeps and a sign-in
// or a sign-out changes. It is drawn whether or not the account has answered, and waits for nothing from the network;
// null while the engine is not open, and while the shell has settled an account the replica is not bound to, as when
// another tab moved the engine first, until the shell catches up.
export function useSyncReplica(product) {
  return useDrawnReplica(useSyncSession(product));
}

// The seat's replica, drawn the same way: the one the shell reads whose copy the browser shows (`SyncReplicas.seat`).
export function useSeatReplica() {
  const replicas = useContext(SyncReplicasContext);
  return useDrawnReplica(replicas?.seat ?? CLOSED);
}

function useDrawnReplica(holder) {
  const session = useSyncExternalStore(holder.subscribe, holder.getSnapshot, holder.getSnapshot);
  const snapshot = useSyncExternalStore(session.engine?.observeEngine ?? boot.subscribe, session.engine?.getSnapshot ?? boot.getSnapshot, boot.getSnapshot);
  const drawn = session.ready && snapshot !== null && (!session.account || snapshot.account === session.account);
  return useMemo(() => (drawn ? { engine: session.engine, state: snapshot.state, account: snapshot.account, binding: snapshot.binding } : null),
    [drawn, session.engine, snapshot?.binding, snapshot?.state]);
}

// The engine of `product`'s bound replica whose account the shell has settled, or null during boot and sign-out.
export function useSyncEngine(product) {
  const session = useSession(product);
  const replica = useSyncReplica(product);
  return session.signedIn && replica?.state === 'bound' ? replica.engine : null;
}

// The scope's snapshot of `product`'s replica this tab draws, held for the document; the placeholder while it draws none,
// so no room draws another seat's records.
export function useSyncRecords(product, scope) {
  const session = useSession(product);
  const replica = useSyncReplica(product);
  const observation = useMemo(() => session.ready ? session.engine.observe(scope) : idle, [session.engine, session.ready, scope]);
  const snapshot = useSyncExternalStore(observation.subscribe, observation.getSnapshot, observation.getSnapshot);
  return replica ? snapshot : EMPTY;
}

// How much of `scope` the device's copy of `product` holds: `device` signed out, where the device's own records are all
// there are; `ready` once the account's came whole; `loading` while they are on their way, and `failed` while they cannot come.
export function readState({ state, connection, authPaused, upgradeRequired }, records) {
  if (state === 'anon') return 'device';
  if (records.firstPullComplete) return 'ready';
  if (!records.loaded) return 'loading';
  return connection === 'online' && !authPaused && !upgradeRequired ? 'loading' : 'failed';
}

// The same for what this tab draws, told anew as the server answers or stops answering.
export function useReadState(product, scope) {
  const replica = useSyncReplica(product);
  const records = useSyncRecords(product, scope);
  return replica ? readState(replica.engine.getSnapshot(), records) : 'loading';
}

// The product's notices in its replica this tab draws, the same way.
export function useSyncNotices(product) {
  const session = useSession(product);
  const replica = useSyncReplica(product);
  const observation = useMemo(() => session.ready ? session.engine.observeNotices(product) : quiet, [session.engine, session.ready, product]);
  const snapshot = useSyncExternalStore(observation.subscribe, observation.getSnapshot, observation.getSnapshot);
  return replica ? snapshot : NO_NOTICES;
}
