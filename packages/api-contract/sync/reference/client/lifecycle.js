// §7.10 the replica lifecycle (sign-in by the lineage rule, sign-out, discard), §7.11 the fork guard
// and re-identify, §7.3's engine start, §7.5 step 1's epoch change, and §7.12's `activeReplicaChanged`,
// which announces every change of `activeReplica()` in `ctx.events`.

import { helloNamesComposition } from '../core/composition.js';
import { moveEntry, REPLICA_MACHINE, transition, TransitionError } from '../core/machines.js';
import { hashText } from '../core/encoding.js';
import { jcs } from '../core/jcs.js';
import { recordKey, stampsOf } from '../core/rows.js';
import { isEmpty } from './dependents.js';
import { releaseAll } from './hold.js';
import { bindReferences, giveUpUnread } from './inverse.js';
import { adoptJournal, discardJournal, invalidateEpochs, releaseJournal } from './journal.js';
import { Replica } from './replica.js';
import { effectsOf } from './projections.js';
import { ProductShare } from './share.js';

// §7.12: `activeReplica()` answers `replica` where it answered `previous`.
function announce(ctx, previous, replica) {
  if (previous !== replica) ctx.events?.push({ event: 'activeReplicaChanged', previous, replica });
}

export function reidentify(replica, ctx) {
  transition(REPLICA_MACHINE, replica.meta.state, 'reidentify', replica.meta.state);
  const previous = replica.meta.replica;
  replica.meta.replica = ctx.newReplicaId();
  replica.meta.nextN = 1;
  replica.meta.ackThrough = 0;
  for (const entry of replica.entries()) if (entry.state === 'sent') moveEntry(replica, ctx.ended, entry, 'reidentify');
  if (ctx.device?.activeReplica === replica) announce(ctx, previous, replica.meta.replica);
}

// A sent entry that goes no further under its `n` gives it back: the entry and every later sent one return to `ready`.
export function giveNumberBack(replica, ended, entry) {
  const { n } = entry;
  replica.meta.nextN = n;
  for (const later of replica.entries().filter((other) => other.state === 'sent' && other.n >= n)) moveEntry(replica, ended, later, 'rewind');
}

// D-2: the engine instance takes a fresh actor at every process launch and at every re-identify.
export function renewActor(ctx) {
  ctx.actor = ctx.newActor();
}

// The epoch is of the server this store speaks to, so what belongs to a product its registry does not declare keeps the
// cursor and the acknowledgements another server gave (§7.10).
export function epochChange(replica, ctx, epoch) {
  const own = ProductShare.declaredBy(ctx.registry);
  bindReferences(replica, replica.meta.serverEpoch);
  replica.meta.serverEpoch = epoch;
  for (const [scope, cursor] of Object.entries(replica.cursors)) if (own.holdsScope(scope)) cursor.cursor = null;
  own.dropPulled(replica, ['staging']);
  for (const entry of replica.entries()) {
    if (entry.state !== 'acked' || entry.resultEpoch === epoch || !own.holdsEntry(entry)) continue;
    if (entry.intent.cmd && entry.writeTargets === undefined) {
      const { references } = ctx.registry;
      const proposed = references.ofCommand(entry.scope, entry.intent.cmd, 'creation');
      const named = references.ofCommand(entry.scope, entry.intent.cmd);
      entry.writeTargets = (entry.predict ?? []).flatMap((delta) => {
        const creations = proposed.filter((ref) => ref.t === delta.t);
        const sources = creations.length ? creations : named.filter((ref) => ref.t === delta.t);
        if (sources.length !== 1 || entry.predict.filter((other) => other.t === delta.t).length !== 1) return [];
        return [{ t: delta.t, from: sources[0].id, id: delta.id, ...(delta.born === undefined ? {} : { born: delta.born }) }];
      });
    }
    for (const projection of entry.predictions ?? []) { delete projection.covered; delete projection.resultSeq; }
    moveEntry(replica, ctx.ended, entry, 'epoch');
  }
  invalidateEpochs(replica, epoch);
  reidentify(replica, ctx);
  renewActor(ctx);
}

// §7.3 and §7.11 at engine start: every held entry is released, the journal keeps only what an unsettled
// request reads, the instance takes a new actor, and a
// native store (options.backupGuard given: the backup-excluded copy, or null when missing) whose
// forkGuard differs from that copy re-identifies every replica under a new forkGuard. A store without
// a forkGuard mints its first. Web runs no fork guard and passes no backupGuard.
// Answers {actor, reidentified, pendingSignIn?}; a pending sign-in is resumed by the caller.
export function engineStart(device, ctx, options = {}) {
  for (const replica of device.replicas) {
    releaseAll(replica, ctx.registry, ctx.ended);
    releaseJournal(replica);
  }
  renewActor(ctx);
  device.awaitsHello = helloNamesComposition(ctx.registry);
  let reidentified = false;
  if (Object.hasOwn(options, 'backupGuard')) {
    if (device.meta.forkGuard !== undefined && options.backupGuard !== device.meta.forkGuard) {
      for (const replica of device.replicas) reidentify(replica, ctx);
      reidentified = true;
    }
    if (device.meta.forkGuard === undefined || reidentified) device.meta.forkGuard = ctx.newForkGuard();
  }
  const answer = { actor: ctx.actor, reidentified };
  if (device.meta.pendingSignIn) answer.pendingSignIn = device.meta.pendingSignIn;
  return answer;
}

function entriesOf(registry, replica, product) {
  const own = ProductShare.declaredBy(registry);
  return replica.entries().filter((entry) => registry.productOfRef(entry.scope) === product && own.holdsEntry(entry));
}

// The count, by type, of the records (scope, t, id) a product's entries create or change.
export function anonCount(registry, replica, product) {
  const records = new Map();
  for (const entry of entriesOf(registry, replica, product)) {
    for (const { scope, d } of effectsOf(entry)) for (const delta of d) records.set(`${scope}|${recordKey(delta.t, delta.id)}`, delta.t);
  }
  const counts = {};
  for (const t of [...records.values()].sort()) counts[t] = (counts[t] ?? 0) + 1;
  return counts;
}

export function observeEntries(replica) {
  for (const entry of replica.entries()) {
    replica.observe([entry.stamp, ...effectsOf(entry).flatMap(({ d }) => d.flatMap(stampsOf))]);
  }
}

// Whether an answer's pinned work is the work its question counts now; an answer without pins
// is given to the question as it stands.
function sameCounted(pinned, counted) {
  return pinned === undefined || (pinned.length === counted.length && pinned.every((localId, index) => localId === counted[index]));
}

// The products whose device rows this store's own registry declares, of those the replica holds rows of.
function ownRowProducts(registry, replica) {
  return Object.keys(replica.device).filter((product) => Object.hasOwn(registry.products, product)).sort();
}

function pendingDeviceRows(ctx, replica, product) {
  const rows = replica.device[product] ?? {};
  return (ctx.pendingDeviceWork?.(product, rows) ?? []).slice().sort().map((key) =>
    `device:${product}:${key}:${hashText(jcs(rows[key]))}`);
}

// §7.10 step 3 Add, and a carry's (§7.13): `source`'s entries go after `target`'s own, its device rows are merged as the
// product merges them, and its notices and undo journal go along.
export function adoptWork(target, source, ctx) {
  giveUpUnread(target, source);
  let nextOrder = target.nextCommitOrder();
  for (const entry of source.entries()) {
    entry.commitOrder = nextOrder++;
    target.outbox.push(entry);
  }
  for (const [product, rows] of Object.entries(source.device)) {
    const kept = target.deviceRows(product);
    const merged = ctx.adoptDeviceRows?.(product, rows, kept);
    if (merged !== undefined) {
      target.device[product] = merged;
      continue;
    }
    const pending = ctx.pendingDeviceWork?.(product, rows) ?? [];
    if (pending.some((key) => Object.hasOwn(kept, key) && jcs(kept[key]) !== jcs(rows[key])))
      throw new Error('device-work-adoption-conflict');
    for (const [key, value] of Object.entries(rows)) if (!Object.hasOwn(kept, key)) kept[key] = value;
  }
  target.notices.push(...source.notices);
  adoptJournal(target, source);
}

// Turns the entries of a bound or dormant replica into device rows as the product's hook says: `entriesToRows` answers
// the product's rows and, by local id, the intent each entry it took from is left with. Where `meeting` is given, the hook
// takes only the entries that meet one of those rows. An entry left with nothing ends with no notice, and one that keeps
// something is sent anew.
export function turnEntriesIntoRows(replica, ctx, product, meeting) {
  const turned = ctx.entriesToRows?.(product, { ...replica.holding(product), meeting });
  if (turned === undefined) return;
  replica.device[product] = turned.rows;
  for (const [localId, intent] of Object.entries(turned.intents)) {
    const entry = replica.entry(localId);
    if (entry.state === 'sent') giveNumberBack(replica, ctx.ended, entry);
    if (entry.state === 'acked') moveEntry(replica, ctx.ended, entry, 'epoch');
    if (isEmpty(ctx.registry, { intent })) {
      moveEntry(replica, ctx.ended, entry, 'silent-fold');
      continue;
    }
    entry.intent = intent;
    delete entry.predict;
  }
}

// Sign-in as `account`, after a hello whose holdsRecords is given. `decisions[product]` is 'add' or
// 'discard', answering the question whose entry ids and device-work bytes `counted[product]` pins.
// An incomplete sign-in changes nothing past the release of holds; changed work is asked again.
// What belongs to a product the registry does not declare is neither counted nor moved: it stays in the replica it was
// written in, until a carry takes it (§7.13), so the anon replica stays too, and is not rebound in place.
export function signIn(device, ctx, { account, holdsRecords, decisions = {}, counted = {} }) {
  const { registry } = ctx;
  const own = ProductShare.declaredBy(registry);
  const previous = device.activeReplica?.id;
  const anon = device.anonReplica();
  if (anon) releaseAll(anon, registry, ctx.ended);
  const due = Object.keys(registry.products).sort().flatMap((product) => {
    if (!anon || !holdsRecords[product]) return [];
    const entries = entriesOf(registry, anon, product);
    const pending = pendingDeviceRows(ctx, anon, product);
    if (!entries.length && !pending.length) return [];
    return [{ kind: 'signed-out', product, count: anonCount(registry, anon, product),
      counted: [...entries.map((entry) => entry.localId), ...pending], ...(pending.length ? { pending: pending.length } : {}) }];
  });
  const answered = (decision) => (decisions[decision.product] === 'add' || decisions[decision.product] === 'discard')
    && sameCounted(counted[decision.product], decision.counted);
  if (!due.every(answered)) {
    device.meta.pendingSignIn = { account };
    return { complete: false, due };
  }

  for (const decision of due) {
    if (decisions[decision.product] !== 'discard') continue;
    for (const entry of entriesOf(registry, anon, decision.product)) moveEntry(anon, ctx.ended, entry, 'discard');
    discardJournal(anon, registry, decision.product);
    delete anon.device[decision.product];
  }

  const hasAnonWork = anon && (anon.entries().some((entry) => own.holdsEntry(entry))
    || ownRowProducts(registry, anon).some((product) => pendingDeviceRows(ctx, anon, product).length > 0));
  const staysAnon = anon && own.isOutgrownBy(anon);
  let target = device.dormantOf(account);
  if (target) {
    target.meta.state = transition(REPLICA_MACHINE, 'dormant', 'sign-in', 'bound');
    own.dropPulled(target, ['cursors', 'staging']);
  } else if (hasAnonWork && !staysAnon) {
    target = anon;
    anon.meta.state = transition(REPLICA_MACHINE, 'anon', 'sign-in', 'bound');
    anon.meta.account = account;
  } else {
    target = device.add(Replica.fresh({ replica: ctx.newReplicaId(), state: transition(REPLICA_MACHINE, null, 'sign-in', 'bound'), account }));
  }

  if (hasAnonWork && anon !== target) {
    adoptWork(target, staysAnon ? own.takeFrom(anon, anon.meta) : anon, ctx);
    transition(REPLICA_MACHINE, 'anon', 'sign-in', staysAnon ? 'anon' : 'deleted');
    if (!staysAnon) device.remove(anon);
  }
  for (const product of Object.keys(registry.products)) turnEntriesIntoRows(target, ctx, product);
  for (const entry of target.outbox) entry.lineage = account;
  observeEntries(target);
  target.meta.authPaused = false;
  // An anon replica left beside the bound one holds only the readable trees a person opened signed out, which nothing
  // reconciles while it is inactive: they go, so they do not stay with whoever is at the device next.
  const left = device.anonReplica();
  if (left && left !== target) {
    const held = new Set(['confirmed', 'spentIds', 'cursors', 'staging', 'known'].flatMap((part) => Object.keys(left[part])));
    for (const scope of held) {
      if (!own.holdsScope(scope) || !['tree', 'overlay'].includes(registry.scopeKindOf(scope))) continue;
      left.forgetScope(scope);
      delete left.known[scope];
    }
  }
  delete device.meta.pendingSignIn;
  device.activeReplica = target;
  announce(ctx, previous, target.id);
  return { complete: true, due };
}

// Cancelling the incomplete sign-in as `account`: its record goes, the anon replica stays active with its work, and
// nothing resumes at the next engine start. It answers the credential the caller deletes, `account`'s, even when
// another account's sign-in is the one pending. A sign-in that completed leaves nothing to cancel.
export function cancelSignIn(device, account) {
  if (device.activeReplica.meta.state !== 'anon') throw new TransitionError('no sign-in is pending');
  if (device.meta.pendingSignIn?.account === account) delete device.meta.pendingSignIn;
  return { credential: account };
}

// Whether an answer finishes a sign-out whose question stands as `question`: Keep always, and Discard only for the work
// it pinned (`counted`) as the question counts it now.
export function signOutFinishes({ choice, counted }, question) {
  return choice === 'keep' || (choice === 'discard' && sameCounted(counted, question.counted));
}

// Sign-out after the caller's flush (at most SIGNOUT_FLUSH_MS). Without a finish (`choice` keep, the
// confirm when nothing is left, or discard) it answers the question {unsent, ready, sent, counted},
// the counted local ids of the ready and sent entries and the byte-pinned durable device work
// (Discard cannot recall a sent entry that may have
// landed). Keep covers every entry; a Discard whose pinned `counted` differs from the entries now is
// asked again. The finish resolves acked entries, which the server holds, and makes the anon replica active,
// unpaused: the credential that paused it goes with the account (§9.1).
export function signOut(device, ctx, { choice, counted } = {}) {
  const own = ProductShare.declaredBy(ctx.registry);
  const bound = device.activeReplica;
  const previous = bound.id;
  releaseAll(bound, ctx.registry, ctx.ended);
  const unsent = bound.entries().filter((entry) => own.holdsEntry(entry) && (entry.state === 'ready' || entry.state === 'sent'));
  // Products identify durable device work that has not yet become an outbox entry. Pin its bytes so
  // Discard asks again if typing changed after the question, even when its device key did not.
  const pending = ownRowProducts(ctx.registry, bound).flatMap((product) => pendingDeviceRows(ctx, bound, product));
  const question = {
    unsent: unsent.length + pending.length,
    ready: unsent.filter((entry) => entry.state === 'ready').length,
    sent: unsent.filter((entry) => entry.state === 'sent').length,
    counted: [...unsent.map((entry) => entry.localId), ...pending],
    ...(pending.length ? { pending: pending.length } : {}),
  };
  if (!signOutFinishes({ choice, counted }, question)) return { complete: false, ...question };
  for (const entry of bound.entries()) if (entry.state === 'acked' && own.holdsEntry(entry)) moveEntry(bound, ctx.ended, entry, 'resolve');
  if (choice === 'keep') {
    bound.meta.state = transition(REPLICA_MACHINE, 'bound', 'sign-out-keep', 'dormant');
    own.dropPulled(bound);
    // Device rows hold durable product work, including edits behind frozen command payloads.
    // Keep retains them with this account's dormant replica; Discard deletes the entire replica.
  } else {
    discardReplica(device, ctx, bound, 'sign-out-discard');
  }
  device.activeReplica = device.anonReplica() ?? device.add(Replica.fresh({ replica: ctx.newReplicaId(), state: 'anon' }));
  device.activeReplica.meta.authPaused = false;
  announce(ctx, previous, device.activeReplica.id);
  return { complete: true, ...question };
}

export function discardUnsent(device, ctx, replica) {
  discardReplica(device, ctx, replica, 'discard');
}

// A Discard deletes the replica. One that holds what belongs to a product the registry does not declare stays, dormant,
// with that alone, until a carry takes it (§7.13).
function discardReplica(device, ctx, replica, event) {
  const own = ProductShare.declaredBy(ctx.registry);
  transition(REPLICA_MACHINE, replica.meta.state, event, 'deleted');
  for (const entry of replica.entries()) if (own.holdsEntry(entry)) moveEntry(replica, ctx.ended, entry, 'discard');
  if (!own.isOutgrownBy(replica)) {
    device.remove(replica);
    return;
  }
  own.takeFrom(replica, replica.meta);
  replica.meta.state = 'dormant';
}
