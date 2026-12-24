// §7.10 Sign-out of A as the session it is, in a shared store (§2.5 A shared store): the open sign-out is a row,
// `DeviceMeta.signOut`, which names who began it, so every instance of the store stops the replica's sender with it and
// one that finds its holder gone ends it as a Cancel does. The question and the finish themselves are `signOut`'s
// (lifecycle.js). The web's engine keeps this row under its own names until it runs the client library
// (sync-client.md §12).

import { TransitionError } from '../core/machines.js';
import { releaseAll } from './hold.js';
import { signOut } from './lifecycle.js';
import { oweSessionEnd } from './session.js';

// Step 1: every held entry is released, and the sender flushes until `deadline`. An instance that is offline flushes
// nothing, so its sign-out opens at the decision.
export function beginSignOut(device, ctx, { holder, online = true }) {
  if (device.activeReplica.meta.state !== 'bound') throw new TransitionError('a sign-out needs a bound account');
  if (device.meta.signOut) throw new TransitionError('a sign-out is open');

  releaseAll(device.activeReplica, ctx.registry, ctx.ended);
  device.meta.signOut = online ? { holder, phase: 'flush', deadline: ctx.deviceNow + ctx.limits.SIGNOUT_FLUSH_MS } : { holder, phase: 'decision' };
}

// The flush ends at its deadline, or once the replica holds nothing ready or sent. Answers the phase the open sign-out
// is in then, or null with none open.
export function flushSignOut(device, ctx) {
  const open = device.meta.signOut;
  if (!open) return null;

  const unsent = device.activeReplica.outbox.some((entry) => entry.state === 'ready' || entry.state === 'sent');
  if (open.phase === 'flush' && (ctx.deviceNow >= open.deadline || !unsent)) device.meta.signOut = { holder: open.holder, phase: 'decision' };
  return device.meta.signOut.phase;
}

// Whether the open sign-out stops the sender: from its decision on, and past its flush's deadline.
export function signOutHolds(device, deviceNow) {
  const open = device.meta.signOut;
  return open !== undefined && (open.phase !== 'flush' || deviceNow >= open.deadline);
}

// The question (no `choice`) or the finish of the sign-out `holder` began, or of one no row holds when `holder` is not
// given: another's, or one a Cancel ended meanwhile, throws. The question ends the flush. A finish given the session the
// store knew (`knownSession`, the browser's) leaves a store that has heard of another since as it is. The finish closes the
// sign-out, owes the session of the account its end, and with `cleanup` records in the same transaction the cleanup its
// caller owes the device, under that token.
export function signOutAs(device, ctx, { holder, choice, counted, cleanup, knownSession } = {}) {
  if (device.meta.signOut?.holder !== holder) throw new TransitionError('the open sign-out is not this one');
  if (knownSession !== undefined && (device.meta.session?.id ?? null) !== knownSession) return { complete: false };

  const { account } = device.activeReplica.meta;
  if (device.meta.signOut) device.meta.signOut = { holder, phase: 'decision' };
  const answer = signOut(device, ctx, { choice, counted });
  if (!answer.complete) return answer;

  delete device.meta.signOut;
  oweSessionEnd(device, account);
  if (cleanup !== undefined) device.meta.cleanupOwed = { account, token: cleanup };
  return answer;
}

// Cancel ends the open sign-out with A signed in: the sender resumes, and the released holds stay released. With
// `holder` it ends only that holder's, which is what an instance does that finds the holder gone. Answers whether one
// ended.
export function cancelSignOut(device, holder) {
  const open = device.meta.signOut;
  if (!open || (holder !== undefined && open.holder !== holder)) return false;

  delete device.meta.signOut;
  return true;
}

// The cleanup a finish recorded is done: its record goes, unless a later finish recorded another. Answers whether it went.
export function clearCleanup(device, token) {
  if (device.meta.cleanupOwed?.token !== token) return false;

  delete device.meta.cleanupOwed;
  return true;
}
