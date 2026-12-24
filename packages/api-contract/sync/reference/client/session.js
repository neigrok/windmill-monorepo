// The browser's own (§2.5 `DeviceMeta.session`, §7.10 Credentials, §9.1). Its credential is a session cookie the engine
// never sees, so the store keeps the session the page's read of the account found, by its id, binds only for a session it
// still holds, and owes a session the person ended here its end. A host whose engine holds the credential keeps none of
// this and signs in by account (lifecycle.js). The web's engine keeps its own copy of these steps until it runs the
// client library (sync-client.md §12).

import { TransitionError } from '../core/machines.js';
import { signIn } from './lifecycle.js';

// The replica ids a store remembers having let go: every id a session can still name, with the ids its replicas hold.
export const FORMER_REPLICAS_KEPT = 32;

const knownSession = (device) => device.meta.session?.id ?? null;
const holdsSession = (device, id) => device.meta.session?.id === id && device.meta.session.state === 'held';
const owedSession = (device) => (device.meta.session?.state === 'owed' ? device.meta.session.id : null);

// A store bound to the account of the session the browser holds, which neither holds nor let go of the replica that
// session last pushed for here, was cleared by the browser. It tells that once: the transaction that finds it marks the
// store with the account and emits `sync-store-cleared`.
function markCleared(device, ctx) {
  const { session } = device.meta;
  const { state, account } = device.activeReplica.meta;
  if (!session?.pushedReplica || device.meta.storeCleared || state !== 'bound' || account !== session.account) return;
  const named = [...device.replicas.map(({ id }) => id), ...(device.meta.formerReplicas ?? [])];
  if (named.includes(session.pushedReplica)) return;

  device.meta.storeCleared = { account };
  ctx.telemetry.push({ event: 'sync-store-cleared' });
}

// What a read of the account found of the browser's session: `{id, account, pushedReplica}`, or null where it holds none.
// `since` is the session this store knew as the read was asked. The store keeps the session it names as `held`, unless
// the person ended that one here: a read from before says it still. A bound replica pauses while the browser holds no
// session of its account, and resumes once it does; a paused anon replica resumes once the browser holds none. A read
// another instance overtook, the store having heard of another session since or still owing one its end, changes nothing
// and answers false.
export function hearSession(device, ctx, read, since = knownSession(device)) {
  const overtaken = knownSession(device) !== (read?.id ?? null) && (knownSession(device) !== since || owedSession(device) !== null);
  if (overtaken) return false;

  const { meta } = device.activeReplica;
  const known = device.meta.session;
  const held = read !== null && (known?.id !== read.id || known.state === 'held') ? { ...read, state: 'held' } : null;
  if (held) device.meta.session = held;
  meta.authPaused = meta.state === 'bound' ? held?.account !== meta.account : read !== null && meta.authPaused;
  markCleared(device, ctx);
  return true;
}

// Sign-in for the session `session`, as the account it is of. A store that no longer holds that session binds nothing
// and answers `superseded`; one bound to the account already is complete. Where the sign-in `asks` nothing more, work that
// changed since its answers joins the account whole. The browser keeps no `pendingSignIn`: each read of the account asks
// again.
export function signInBySession(device, ctx, { session, holdsRecords, decisions, counted, asks = true }) {
  if (!holdsSession(device, session)) return { complete: false, superseded: true };
  if (device.meta.signOut) throw new TransitionError('a sign-out is open');
  const { account } = device.meta.session;
  const { state, account: bound } = device.activeReplica.meta;
  if (state === 'bound' && bound !== account) throw new TransitionError('another account is bound');
  if (state === 'bound') return { complete: true, due: [] };

  const answered = signIn(device, ctx, { account, holdsRecords, decisions, counted });
  const result = answered.complete || asks ? answered : signIn(device, ctx, { account, holdsRecords: {} });
  delete device.meta.pendingSignIn;
  markCleared(device, ctx);
  return result;
}

// The Cancel of the sign-in `session` began: the store owes that session its end, and from this transaction on no
// instance binds it for that session. Answers false, changing nothing, where the store is bound already or holds that
// session no longer.
export function cancelSignInBySession(device, session) {
  if (device.activeReplica.meta.state === 'bound' || !holdsSession(device, session)) return false;

  device.meta.session.state = 'owed';
  return true;
}

// A finished sign-out of `account` owes the session of that account its end.
export function oweSessionEnd(device, account) {
  const { session } = device.meta;
  if (session?.account === account && session.state === 'held') session.state = 'owed';
}

// The server answered the end of `session` (§7.10 Credentials): the store owes it no longer, and the active anon
// replica unpauses (§9.1).
export function endSession(device, session) {
  if (owedSession(device) === session) device.meta.session.state = 'ended';
  const { meta } = device.activeReplica;
  if (meta.state === 'anon') meta.authPaused = false;
}

// A store that keeps a session remembers the ids it lets go, one a re-identify replaced and a removed replica's, the
// latest FORMER_REPLICAS_KEPT of them. `held` is the ids its replicas held before the transaction.
export function rememberLetGo(device, held) {
  if (!device.meta.session) return;
  const kept = new Set(device.replicas.map(({ id }) => id));
  const former = held.filter((id) => !kept.has(id));
  if (former.length) device.meta.formerReplicas = [...(device.meta.formerReplicas ?? []), ...former].slice(-FORMER_REPLICAS_KEPT);
}
