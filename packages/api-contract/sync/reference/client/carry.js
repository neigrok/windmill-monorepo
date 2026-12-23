// §7.13 the carry: one product goes from the store it shared (`shared`) to a store of its own (`own`), each a Device.
// `ctx` is the own store's: its registry declares the product, and its hooks are the product's. Each step is one local
// transaction of one store, and a carry cut short after any of them, or failed, is run again from the start.

import { Cursor } from '../core/wire.js';
import { moveEntry } from '../core/machines.js';
import { releaseAll } from './hold.js';
import { adoptWork, giveNumberBack, observeEntries, turnEntriesIntoRows } from './lifecycle.js';
import { Replica } from './replica.js';
import { ProductShare } from './share.js';

// Whether a store's record says the product was carried: out of the shared store, or into its own.
export const holdsRecord = (device, product) => (device.meta.carried ?? []).includes(product);

// Until one of the two stores holds the record, the product lives in the shared one: its room reads and writes there, and
// its own store says no hello.
export const livesInOwnStore = (shared, own, product) => holdsRecord(shared, product) || holdsRecord(own, product);

function record(device, product) {
  device.meta.carried = [...new Set([...(device.meta.carried ?? []), product])].sort();
}

// Whether a replica holds work of the product: an entry of it, or a device row no entry carries.
function holdsWork(replica, ctx, product) {
  const share = new ProductShare(ctx.registry, [product]);
  return replica.entries().some((entry) => share.holdsEntry(entry))
    || (ctx.pendingDeviceWork?.(product, replica.device[product] ?? {}) ?? []).length > 0;
}

// The replica of the shared store a product's room reads and writes while its carry has not come through: the signed-out
// one while it holds work of the product, which no account was told of, and otherwise the active one.
export function roomReplica(shared, ctx, product) {
  const anon = shared.anonReplica();
  return anon && holdsWork(anon, ctx, product) ? anon : shared.activeReplica;
}

// The product's share of a replica as the own store keeps it: a new replica id, a first pull still to come, and every entry
// `ready`, the answered ones too, since no answer of the server it leaves holds at the one it goes to. The rows stay with
// their cursor and the epoch they were read under, which is the cursor's: the shared store may have met another since.
function takenShare(replica, share, ctx, product) {
  const source = replica.clone();
  releaseAll(source, ctx.registry, ctx.ended);
  const taken = share.takeFrom(source, { ...source.meta, replica: ctx.newReplicaId(), nextN: 1, ackThrough: 0, authPaused: false });
  if (taken.journal.length + taken.inverses.length + taken.cancellations.length > 0) throw new Error(`${product} keeps an undo journal, which no carry takes`);
  const isMixed = ({ scope, predictions = [] }) => [scope, ...predictions.map((group) => group.scope)].some((name) => share.holdsScope(name));
  if (source.entries().some(isMixed)) throw new Error(`an entry of ${product} and another product, which no carry splits`);

  taken.staging = {};
  for (const cursor of Object.values(taken.cursors)) {
    cursor.booted = false;
    if (cursor.cursor !== null) taken.meta.serverEpoch = Cursor.decode(cursor.cursor).e;
  }
  for (const entry of taken.entries()) {
    if (entry.state === 'sent') moveEntry(taken, ctx.ended, entry, 'reidentify');
    if (entry.state === 'acked') moveEntry(taken, ctx.ended, entry, 'epoch');
  }
  if (taken.meta.state !== 'anon') turnEntriesIntoRows(taken, ctx, product);
  return taken;
}

// Step 1, while neither store holds the record: the own store becomes a copy of what the shared one holds of the
// product, whatever an earlier run left in it, with the shared store's seat.
function copyShare(shared, own, ctx, product, share) {
  const active = shared.activeReplica;
  const takes = new Map(shared.replicas.filter((replica) => replica === active || share.isHeldBy(replica))
    .map((replica) => [replica, takenShare(replica, share, ctx, product)]));
  own.replicas = [...takes.values()];
  own.activeReplica = takes.get(active);
  if (shared.meta.pendingSignIn) own.meta.pendingSignIn = structuredClone(shared.meta.pendingSignIn);
  else delete own.meta.pendingSignIn;
  askAgain(own, ctx, product, share);
  for (const replica of own.replicas) if (replica.meta.state === 'dormant') share.dropPulled(replica);
}

// Signed-out work beside a signed-in seat, as a sign-in between a failed run and the next leaves it, asks its own Add or
// Discard (§7.10): the sign-in is pending again, and the account's replica waits for it.
function askAgain(own, ctx, product, share) {
  const anon = own.anonReplica();
  if (!anon || anon === own.activeReplica || !holdsWork(anon, ctx, product)) return;
  const { meta } = own.activeReplica;
  meta.state = 'dormant';
  share.dropPulled(own.activeReplica);
  own.meta.pendingSignIn = { account: meta.account };
  own.activeReplica = anon;
}

// Step 1 once a record stands: what an earlier build, put back over the shared store, has written there since is added to
// the own store, and nothing in the own store is removed. An entry or notice it already took is not taken twice.
function addLateShare(shared, own, ctx, product, share) {
  for (const replica of shared.replicas.filter((candidate) => share.isHeldBy(candidate))) {
    const late = takenShare(replica, share, ctx, product);
    const { state, account } = late.meta;
    const target = own.replicas.find(({ meta }) => (state === 'anon' ? meta.state === 'anon' : meta.account === account))
      ?? own.add(Replica.fresh({ replica: ctx.newReplicaId(), state: state === 'anon' ? 'anon' : 'dormant', ...(account === undefined ? {} : { account }) }));
    const signedOut = state === 'anon' ? late : own.anonReplica();
    const takers = state === 'anon' ? own.replicas.filter((other) => other !== target) : [late];
    if (signedOut) for (const taker of takers) giveUpTaken(signedOut, taker, ctx, product);
    late.outbox = late.outbox.filter(({ localId }) => !target.entry(localId));
    late.notices = late.notices.filter(({ id }) => !target.notices.some((notice) => notice.id === id));

    if (target.meta.state === 'bound') takeLaterRows(target, late);
    if (target.meta.state !== 'anon') turnEntriesIntoRows(target, ctx, product, late.deviceRows(product));
    adoptWork(target, late, ctx);
    target.observe([late.meta.hlcHigh]);
    target.raiseAdmittedHigh([late.meta.admittedHigh]);
    observeEntries(target);
  }
  askAgain(own, ctx, product, share);
}

// Work a sign-in between two runs gave an account stands signed out in one store and with that account in the other. The
// account keeps it, and nobody signed out reads what it wrote in it since. An entry is known by its id, and a row under a
// minted id goes with the entry that sends it.
function giveUpTaken(signedOut, taker, ctx, product) {
  const taken = signedOut.entries().map(({ localId }) => localId).filter((localId) => taker.entry(localId));
  const minted = ctx.mintedRows?.(product, signedOut.holding(product)) ?? {};
  for (const [key, localId] of Object.entries(minted)) {
    if (!Object.hasOwn(taker.deviceRows(product), key)) continue;
    delete signedOut.deviceRows(product)[key];
    taken.push(localId);
  }
  signedOut.outbox = signedOut.outbox.filter(({ localId }) => !taken.includes(localId));
}

// Rows an earlier build pulled since, from the server the own store's rows still come from. The shared store kept none at
// the run before, so what it holds whole is the later.
function takeLaterRows(target, late) {
  if (target.meta.serverEpoch !== null && late.meta.serverEpoch !== target.meta.serverEpoch) return;
  target.meta.serverEpoch = late.meta.serverEpoch;
  for (const [scope, cursor] of Object.entries(late.cursors)) {
    const read = Cursor.decode(cursor.cursor);
    if (read?.m !== 'live' || read.k !== undefined) continue;
    for (const part of ['confirmed', 'spentIds', 'cursors']) {
      if (late[part][scope] === undefined) delete target[part][scope];
      else target[part][scope] = late[part][scope];
    }
  }
}

// Step 2: the shared store records the carry and drops the product's share. A `sent` entry among it leaves no gap: its
// `n` goes back, with every later one. A dormant replica left with nothing goes.
function letGo(shared, ctx, product, share) {
  for (const replica of [...shared.replicas]) {
    const isHeld = share.isHeldBy(replica);
    for (const entry of replica.entries()) if (entry.state === 'sent' && share.holdsEntry(entry)) giveNumberBack(replica, ctx.ended, entry);
    share.takeFrom(replica, replica.meta);
    if (isHeld && replica.meta.state === 'dormant' && replica.holdsNothing()) shared.remove(replica);
  }
  record(shared, product);
}

// The carry at a start, before the own store says anything, as the transactions it commits in order: copy or add, let go, and
// the own store's record, which keeps a later run from ever replacing it. A process that dies between two of them, or one of
// them that fails, leaves the next start to run it again. With nothing left to do it has none.
export function steppedCarry(shared, own, ctx, product) {
  const share = new ProductShare(ctx.registry, [product]);
  const isDone = holdsRecord(shared, product) && holdsRecord(own, product) && !shared.replicas.some((replica) => share.isHeldBy(replica));
  if (isDone) return { kind: 'nothing', steps: [] };
  const isAddition = livesInOwnStore(shared, own, product);
  return {
    kind: isAddition ? 'add' : 'copy',
    steps: [
      () => (isAddition ? addLateShare : copyShare)(shared, own, ctx, product, share),
      () => letGo(shared, ctx, product, share),
      () => record(own, product),
    ],
  };
}
