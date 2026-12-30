// §2.5 A stored row that does not decode, by who else holds it. A row the server gives again (a confirmed row, a staged
// row, a spent id, a cursor record, a known scope) takes its scope with it: the replica forgets the scope, as if it had
// never pulled it, and the next pull boots it. A row nothing else holds (the device's meta, a replica's meta, an outbox
// entry, a reversible act, an inverse request, a cancellation receipt) stops the store's engine, which then writes
// nothing, sends nothing and drops nothing. A notice has its own rule and hides only itself (§7.6). Both read the
// store's canonical form, since a row is told undecodable as it is loaded.

import { Stamp } from '../core/stamp.js';
import { isLife, isObject, isRecordId, isRegister, isScopeRef, isText, membersOf, optional } from '../core/wire-types.js';

const isCount = (value) => Number.isSafeInteger(value) && value >= 0;
const isRow = (row) => isObject(row) && isText(row.t) && isRecordId(row.id) && optional(row.life, isLife) && optional(row.born, Stamp.isValid)
  && optional(row.f, (f) => membersOf(f, isRegister)) && optional(row.x, isObject) && optional(row.v, isObject) && optional(row.seq, isCount);
const isSpentId = (spent) => isObject(spent) && isText(spent.t) && isRecordId(spent.id) && Stamp.isValid(spent.born) && optional(spent.seq, isCount);
const isCursorRec = (record) => isObject(record) && (record.cursor === null || isText(record.cursor)) && isText(record.digest) && typeof record.booted === 'boolean';
const isStaging = (staged) => isObject(staged) && isText(staged.digest) && Array.isArray(staged.rows) && staged.rows.every(isRow);
const isKnownScope = (kind) => kind === 'gone' || kind === 'not-found';

const isDeviceMeta = (meta) => isObject(meta) && optional(meta.forkGuard, isText) && optional(meta.pendingSignIn, (pending) => isObject(pending) && isText(pending.account));
const isReplicaMeta = (meta) => isObject(meta) && isText(meta.replica) && ['anon', 'bound', 'dormant'].includes(meta.state) && optional(meta.account, isText)
  && isCount(meta.nextN) && isCount(meta.ackThrough) && isObject(meta.hlc) && (meta.serverEpoch === null || isText(meta.serverEpoch)) && typeof meta.authPaused === 'boolean';
const isOutboxEntry = (entry) => isObject(entry) && isText(entry.localId) && isText(entry.gestureId) && isScopeRef(entry.scope)
  && ['held', 'ready', 'sent', 'acked'].includes(entry.state) && Stamp.isValid(entry.stamp) && isCount(entry.commitOrder) && isObject(entry.intent);
const isReversibleAct = (act) => isObject(act) && act.version === 1 && isText(act.actId) && Array.isArray(act.sourceEntries);
const isInverseRequest = (request) => isObject(request) && request.version === 1 && isText(request.requestId) && Array.isArray(request.slots);
const isCancellationReceipt = (receipt) => isObject(receipt) && receipt.version === 1 && isText(receipt.inverseActId) && Array.isArray(receipt.units);

// The tables the server gives again, as a replica's canonical form holds each by scope.
const PULLED = [
  { table: 'ConfirmedRow', part: 'confirmed', decodes: (rows) => Array.isArray(rows) && rows.every(isRow) },
  { table: 'SpentId', part: 'spentIds', decodes: (spent) => Array.isArray(spent) && spent.every(isSpentId) },
  { table: 'CursorRec', part: 'cursors', decodes: isCursorRec },
  { table: 'Staging', part: 'staging', decodes: isStaging },
  { table: 'KnownScope', part: 'known', decodes: isKnownScope },
];

// The tables nothing else holds, in the order a replica's are read.
const OWN = [
  { table: 'ReplicaMeta', rows: (replica) => [replica.meta], decodes: isReplicaMeta },
  { table: 'OutboxEntry', rows: (replica) => replica.outbox ?? [], decodes: isOutboxEntry },
  { table: 'ReversibleAct', rows: (replica) => replica.journal ?? [], decodes: isReversibleAct },
  { table: 'InverseRequest', rows: (replica) => replica.inverses ?? [], decodes: isInverseRequest },
  { table: 'CancellationReceipt', rows: (replica) => replica.cancellations ?? [], decodes: isCancellationReceipt },
];

// Every scope of the device that holds a row the server gives again and that does not decode: `{replica, scope, table}`
// each, a scope once for each table that fails in it.
export function undecodableScopes(deviceJson) {
  return deviceJson.replicas.flatMap((replica) => PULLED.flatMap(({ table, part, decodes }) =>
    Object.entries(replica[part] ?? {}).filter(([, stored]) => !decodes(stored)).map(([scope]) => ({ replica: replica.meta?.replica, scope, table }))));
}

// The first table holding a row nothing else holds and that does not decode, or null.
export function corruptTable(deviceJson) {
  if (!isDeviceMeta(deviceJson.meta ?? {})) return 'DeviceMeta';
  for (const replica of deviceJson.replicas) {
    const broken = OWN.find(({ rows, decodes }) => !rows(replica).every(decodes));
    if (broken) return broken.table;
  }
  return null;
}

// The engine that loads such a row forgets its scope whole, in a transaction of its own, and tells each table once, by its
// name alone.
export function forgetUndecodable(device, ctx, lost) {
  for (const { replica, scope } of lost) {
    const holder = device.replica(replica);
    holder.forgetScope(scope);
    delete holder.known[scope];
  }
  for (const table of [...new Set(lost.map((each) => each.table))].sort()) ctx.telemetry.push({ event: 'sync-undecodable', table });
}
