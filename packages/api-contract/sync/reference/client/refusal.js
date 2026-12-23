// §7.7 refusal, recovery and write maps. The restamp rule is one primitive, `moveRegister`; what moves
// with a register (borns, carried lives, guards) reaches later sent entries too, which recover alike.
// Clock-skew recovery also lowers the stamps no unacked entry is the source of (step 1.4).

import { Clock, maxPair } from '../core/clock.js';
import { jcs, sameJson } from '../core/jcs.js';
import { moveEntry } from '../core/machines.js';
import { Stamp } from '../core/stamp.js';
import { RecordMap } from '../core/references.js';
import { DeviceHookError, baseTextKey } from './commit.js';
import { Dependents, deltasOf, isEmpty, removeDependent } from './dependents.js';
import { remapJournal, settleEnded } from './journal.js';
import { effectsOf, mergePredictions, predictionsOf } from './projections.js';

function isQueued(entry) {
  return entry.state === 'held' || entry.state === 'ready';
}

function laterUnacked(replica, entry) {
  return replica.entries().filter((other) => other.commitOrder > entry.commitOrder && (isQueued(other) || other.state === 'sent'));
}

// `register`: 'life' or a field name of `delta`, which writes `scope`: an opted entry's projection is its own
// scope's. A create's born moves with its life; a later delta carrying the life register unchanged (a keyed put
// that keeps presence, §7.1 step 4) follows it.
function moveRegister(replica, entry, scope, delta, register, n, queuedOnly = false) {
  const current = register === 'life' ? delta.life : delta.f?.[register];
  if (!current || current[1] === n) return;
  const o = current[1];
  const createsRecord = register === 'life' && delta.life[0] === 'alive' && delta.born === o;
  if (register === 'life') delta.life = [delta.life[0], n];
  else delta.f[register] = [delta.f[register][0], n];
  if (createsRecord) delta.born = n;
  followRegister(replica, entry, scope, delta, register, o, n, { createsRecord, queuedOnly: queuedOnly || entry.predictions !== undefined });
}

// What follows a record's register from stamp `o` to `n` in the entries after `entry`, in `scope`: the
// borns of a record it creates and the lives that carry it, or the guards on a field.
function followRegister(replica, entry, scope, record, register, o, n, { createsRecord = false, queuedOnly = false } = {}) {
  const sameRecord = (other) => other.t === record.t && sameJson(other.id, record.id);
  for (const later of laterUnacked(replica, entry)) {
    if (queuedOnly && !isQueued(later)) continue;
    if (register === 'life') {
      for (const other of effectsOf(later).filter((effect) => effect.scope === scope).flatMap(({ d }) => d).filter(sameRecord)) {
        if (createsRecord && other.born === o) other.born = n;
        if (other.life?.[1] === o) other.life = [other.life[0], n];
      }
    } else if (later.scope === scope) {
      for (const guard of later.intent.guard ?? []) if (sameRecord(guard) && guard.field === register && guard.stamp === o) guard.stamp = n;
    }
  }
}

// The registers an entry's intent itself writes: those stamped at or after its gesture stamp. A life
// register a keyed put carries unchanged from drawn is older, and only follows its source.
function ownRegisters(entry) {
  const own = [];
  for (const delta of entry.intent.d ?? []) {
    const registers = [...(delta.life ? [['life', delta.life[1]]] : []), ...Object.entries(delta.f ?? {}).map(([name, register]) => [name, register[1]])];
    for (const [register, stamp] of registers) if (Stamp.compare(stamp, entry.stamp) >= 0) own.push([delta, register]);
  }
  return own;
}

const lifeKey = (scope, t, id, stamp) => `${scope}|${t}|${JSON.stringify(id)}|${stamp}`;

// The borns and carried life registers of queued entries above admittedHigh whose source no unacked
// entry holds: no held, ready or sent entry wrote that life register, by a delta or a prediction. Such a
// stamp is a prediction whose command's `ok` gave it no stamp (§7.7 write map): no server checked it.
function unsourced(replica) {
  const unadmitted = (stamp) => Stamp.less(replica.meta.admittedHigh, stamp);
  const written = new Set();
  for (const entry of replica.entries().filter((other) => isQueued(other) || other.state === 'sent')) {
    for (const [delta, register] of ownRegisters(entry)) if (register === 'life') written.add(lifeKey(entry.scope, delta.t, delta.id, delta.life[1]));
    for (const { scope, d } of predictionsOf(entry)) for (const delta of d) if (delta.life) written.add(lifeKey(scope, delta.t, delta.id, delta.life[1]));
  }
  const carried = [];
  for (const entry of replica.entries().filter(isQueued)) {
    for (const delta of entry.intent.d ?? []) {
      const creates = delta.life?.[0] === 'alive' && delta.life[1] === delta.born;
      if (delta.born !== undefined && !creates && unadmitted(delta.born) && !written.has(lifeKey(entry.scope, delta.t, delta.id, delta.born))) carried.push({ delta, key: 'born' });
      if (delta.life && Stamp.less(delta.life[1], entry.stamp) && unadmitted(delta.life[1]) && !written.has(lifeKey(entry.scope, delta.t, delta.id, delta.life[1]))) {
        carried.push({ delta, key: 'life' });
      }
    }
  }
  return carried;
}

// §7.7 step 1: `refused` goes again at its commit position, and every later sent entry the response left
// unanswered after it, numbered anew.
function sendAgain(replica, ctx, refused, lastN) {
  for (const entry of replica.entries()) {
    if (entry !== refused && entry.state === 'sent' && entry.n > lastN) moveEntry(replica, ctx.ended, entry, 'return');
  }
  replica.meta.nextN = lastN + 1;
  moveEntry(replica, ctx.ended, refused, 'recover');
}

// §7.7 step 1 for clock-skew. The caller has already taken the response's offset sample.
function recoverSkew(replica, ctx, refused, lastN) {
  const { meta } = replica;
  const physNow = ctx.deviceNow + meta.serverOffsetMs;
  meta.hlc = maxPair({ ms: physNow, counter: 0 }, Stamp.pairOf(meta.admittedHigh));
  const floor = Stamp.encode({ ...meta.hlc, actor: ctx.actor });
  sendAgain(replica, ctx, refused, lastN);
  const clock = new Clock(meta.hlc, ctx.actor, () => physNow);
  let high = meta.admittedHigh;
  const plan = replica.entries().filter(isQueued).map((entry) => ({ entry, own: ownRegisters(entry) }));
  const lowered = unsourced(replica);
  for (const { entry, own } of plan) {
    const n = clock.tick();
    for (const [delta, register] of own) moveRegister(replica, entry, entry.scope, delta, register, n);
    entry.stamp = n;
    high = Stamp.max(high, n);
  }
  // Step 1.4: each takes the lesser of its stamp and the recovered clock's reading, which passes.
  for (const { delta, key } of lowered) {
    if (key === 'born') delta.born = Stamp.min(delta.born, floor);
    else delta.life = [delta.life[0], Stamp.min(delta.life[1], floor)];
  }
  meta.hlc = Stamp.pairOf(high);
  meta.hlcHigh = high;
}

function recoverBase(replica, ctx, refused, lastN) {
  for (const delta of refused.intent.d ?? []) {
    for (const [name, write] of Object.entries(delta.x ?? {})) {
      write.base = { text: refused.baseTexts[baseTextKey(delta.t, delta.id, name)] };
    }
  }
  sendAgain(replica, ctx, refused, lastN);
}

// §7.7 steps 3-4: the dependents of a refused `source` fold into the notice of `origin`, the refused entry
// itself or the one whose notice an orphan's content rides, each naming the scope its entry was committed in.
// A queued dependent part is removed; a sent entry with any dependent part is an orphan, whole in the notice.
// An orphan is no source here: its own dependents are held back (§7.4) until its result, and fold only when
// it is refused.
function foldDependents(replica, ctx, source, origin) {
  const dependents = new Dependents(ctx.registry);
  dependents.absorbEntry(source);
  const folded = [];
  for (const entry of replica.entries().filter((other) => other.commitOrder > source.commitOrder)) {
    const part = dependents.of(entry);
    if (!part.any) continue;
    if (entry.state === 'sent') {
      folded.push({ ...contentOf(entry), scope: entry.scope });
      entry.orphanOf = origin;
      continue;
    }
    if (!isQueued(entry)) continue;
    dependents.absorbPart(entry, part);
    folded.push({ ...removeDependent(entry, part), scope: entry.scope });
    if (isEmpty(ctx.registry, entry)) {
      entry.orphanOf = origin;
      moveEntry(replica, ctx.ended, entry, 'fold');
    }
  }
  return folded;
}

const isObject = (value) => typeof value === 'object' && value !== null && !Array.isArray(value);
const optional = (value, decodes) => value === undefined || decodes(value);
const arrayOf = (value, decodes) => Array.isArray(value) && value.every(decodes);
const membersOf = (value, decodes) => isObject(value) && Object.values(value).every(decodes);
const isText = (value) => typeof value === 'string';
const PRINTABLE = /^[\x20-\x7e]+$/;

// §9.1's wire types, as every engine's decoder reads them: a scope ref's shapes, a record id, a stamped register and life,
// a text write, a delta and a command.
function isScopeRef(value) {
  if (!isText(value) || !PRINTABLE.test(value)) return false;
  const parts = value.split('/');
  if (parts.some((part) => part === '')) return false;
  if (parts[0] === 'self') return parts.length === 2 || (parts.length === 3 && parts[1] === 'overlay');
  return parts.length === 2 && (parts[0] === 'tree' || parts[0] === 'device');
}
const isRecordId = (id) => isText(id) || (Array.isArray(id) && id.length > 0 && id.every(isText));
const isRegister = (pair) => Array.isArray(pair) && pair.length === 2 && Stamp.isValid(pair[1]);
const isLife = (pair) => isRegister(pair) && (pair[0] === 'alive' || pair[0] === 'dead');
const isTextBase = (base) => isObject(base) && (base.rev !== undefined ? Number.isSafeInteger(base.rev) : isText(base.text));
const isTextWrite = (write) => isObject(write) && isText(write.text) && isTextBase(write.base);
const isDelta = (delta) => isObject(delta) && isText(delta.t) && isRecordId(delta.id)
  && optional(delta.life, isLife) && optional(delta.born, Stamp.isValid)
  && optional(delta.f, (f) => membersOf(f, isRegister) && Object.keys(f).every((name) => PRINTABLE.test(name)))
  && optional(delta.x, (x) => membersOf(x, isTextWrite)) && optional(delta.v, isObject);
const isCommand = (cmd) => isObject(cmd) && isText(cmd.name) && cmd.args !== undefined;
const isProjection = (projection) => isObject(projection) && isScopeRef(projection.scope) && arrayOf(projection.d, isDelta);

function isContent(content) {
  return isObject(content) && optional(content.scope, isScopeRef) && optional(content.d, (d) => arrayOf(d, isDelta))
    && optional(content.cmd, isCommand) && optional(content.predictions, (predictions) => arrayOf(predictions, isProjection))
    && optional(content.dependents, (dependents) => arrayOf(dependents, isContent));
}

// §7.6: a stored notice decodes when it has the shape §7.7 writes, each part of the wire type it names, in a scope of a
// product the registry declares. Stored notices come from older builds and other devices, so one that does not decode
// hides only itself: every read passes over it, counts it, and leaves it as stored.
export function decodesAsNotice(notice, registry) {
  return isObject(notice) && isText(notice.id) && isScopeRef(notice.scope) && registry.productOfRef(notice.scope) !== null
    && isText(notice.code) && Number.isSafeInteger(notice.at) && optional(notice.dismissed, (dismissed) => typeof dismissed === 'boolean')
    && isContent(notice.content);
}

const readableNotices = (replica, registry) => replica.notices.filter((notice) => decodesAsNotice(notice, registry));

// How many of the replica's stored notices do not decode: what a reader reports, a count and nothing of their content.
export function unreadNotices(replica, registry) {
  return replica.notices.length - readableNotices(replica, registry).length;
}

// An entry's content as a notice keeps it: a snapshot, which no later recovery, restamp or write map
// changes (§7.7 step 4).
function contentOf(entry) {
  const content = {};
  if (entry.intent.d?.length) content.d = structuredClone(entry.intent.d);
  if (entry.intent.cmd) content.cmd = structuredClone(entry.intent.cmd);
  if (entry.predictions) content.predictions = structuredClone(entry.predictions);
  return content;
}

// §7.7 steps 2-4 for an entry refused by `event`: remove it, fold its dependents, and write its notice.
function refuse(replica, ctx, entry, event, { code, detail }) {
  moveEntry(replica, ctx.ended, entry, event);
  const dependents = foldDependents(replica, ctx, entry, entry.localId);
  const notice = { id: `notice:${entry.localId}`, scope: entry.scope, code, content: contentOf(entry), at: ctx.deviceNow };
  if (detail !== undefined) notice.detail = detail;
  if (dependents.length) notice.content.dependents = dependents;
  replica.notices.push(notice);
  settleEnded(replica, code);
}

// An orphan's refusal, by the server, as outgrown or by a write map, ends it with no notice of its own; its held-back
// dependents fold into the origin's notice, its whole content their source, and show that notice again
// if it was dismissed. An origin notice that is gone or does not decode shows nothing, the orphan's content
// included, so the orphan is refused as an entry of its own: its notice, under its own code, holds its content
// and its dependents, and the origin's stays as stored (§7.6). A gone origin is reported, as no notice is ever deleted;
// one that does not decode is already counted by the reads.
function refuseOrphan(replica, ctx, orphan, event, result) {
  const originId = `notice:${orphan.orphanOf}`;
  const notice = readableNotices(replica, ctx.registry).find((candidate) => candidate.id === originId);
  if (!notice) {
    if (!replica.notices.some((stored) => isObject(stored) && stored.id === originId)) ctx.telemetry.push({ event: 'sync-orphan-origin-gone' });
    delete orphan.orphanOf;
    return refuse(replica, ctx, orphan, event, result);
  }
  moveEntry(replica, ctx.ended, orphan, event);
  const dependents = foldDependents(replica, ctx, orphan, orphan.orphanOf);
  settleEnded(replica, 'refused');
  if (dependents.length === 0) return;
  notice.content.dependents = [...(notice.content.dependents ?? []), ...dependents];
  delete notice.dismissed;
}

// §7.7 steps 2-4 for any entry refused by `event`: an orphan folds into its origin, any other writes its notice.
function refuseEntry(replica, ctx, entry, event, result) {
  if (entry.orphanOf !== undefined) return refuseOrphan(replica, ctx, entry, event, result);
  return refuse(replica, ctx, entry, event, result);
}

// D-17: a product dismisses a notice, which hides it until content folds into it; true iff the replica holds it. A
// notice the replica does not hold, or holds but cannot decode, is left alone: dismissing it changes nothing and is no failure.
export function dismiss(replica, registry, noticeId) {
  const notice = readableNotices(replica, registry).find((candidate) => candidate.id === noticeId);
  if (!notice) return false;
  notice.dismissed = true;
  return true;
}

// §7.6: one product's notices in every scope, each the durable notice whole, but those dismissed (D-17) and those that do
// not decode. It reads no scope's rows, so a notice of a scope the device no longer holds or observes, one known gone
// among them, is still read.
export function noticesOfProduct(replica, registry, product) {
  return readableNotices(replica, registry).filter((notice) => !notice.dismissed && registry.productOfRef(notice.scope) === product);
}

// Observed-scope copy only; the durable notice retains its origin and complete content for discard/copy. A
// dependent folded before dependents named their scope reads as its origin's. A notice that does not decode is passed over.
export function noticesInScope(replica, registry, scope) {
  const project = (content, origin) => {
    const here = content.scope ?? origin;
    const d = [...(here === scope ? content.d ?? [] : []), ...(content.predictions ?? []).filter((item) => item.scope === scope).flatMap(({ d }) => d)];
    const dependents = (content.dependents ?? []).map((child) => project(child, here)).filter(Boolean);
    if (here !== scope && d.length === 0 && dependents.length === 0) return null;
    const out = {};
    if (d.length) out.d = structuredClone(d);
    // Command argument references belong to the origin, never a target's repeated singleton id.
    if (here === scope && content.cmd) out.cmd = structuredClone(content.cmd);
    if (dependents.length) out.dependents = dependents;
    return out;
  };
  return readableNotices(replica, registry).flatMap((notice) => {
    const crossing = notice.content.predictions
      || notice.content.dependents?.some((content) => content.predictions || (content.scope ?? notice.scope) !== notice.scope);
    if (!crossing) return notice.scope === scope ? [notice] : [];
    const content = project(notice.content, notice.scope);
    return content ? [{ ...notice, content }] : [];
  });
}

// §7.4: a ready entry that grew after commit past a request alone ends too-large before it is numbered,
// with its notice, or, an orphan, with none of its own, as a one-intent 413 would end it.
export function refuseOutgrown(replica, ctx, entry) {
  refuseEntry(replica, ctx, entry, 'outgrown', { code: 'too-large' });
}

// A refusal of a sent entry: automatic recovery, or removal, folding and a notice (§7.7 steps 1-5).
export function onRefused(replica, ctx, entry, result, response) {
  if (entry.orphanOf !== undefined) return refuseOrphan(replica, ctx, entry, 'refuse', result);
  if (result.code === 'clock-skew') return recoverSkew(replica, ctx, entry, response.lastN);
  if (result.code === 'base-unknown') return recoverBase(replica, ctx, entry, response.lastN);
  if (result.code === 'out-of-turn') return sendAgain(replica, ctx, entry, response.lastN);
  refuse(replica, ctx, entry, 'refuse', result);
}

// §7.7 write map and E-8: one queued entry renamed by one logical map, atomically. Every delta, guard,
// receipt row, argument and base text key is renamed by its compiled leaves, global mappings first and then scoped ones
// in the scopes the governor mappings leave; then its ScopeRefs follow the governors. `replayed` are
// the mappings that re-address a retained command (step 0): an argument naming its own source moves to
// the record that source now resolves to, even a proposed creation.
function rewriteEntry(registry, entry, map, { predictionOnly = false, replayed = [] } = {}) {
  const { references } = registry;
  const scope = entry.scope;
  const moves = new Map();
  for (const mapping of predictionOnly ? [] : replayed) {
    if (registry.type(mapping.t)?.idSpace !== 'global' && map.scope(mapping.scope) !== map.scope(scope)) continue;
    for (const target of entry.writeTargets ?? []) {
      if (target.t === mapping.t && sameJson(target.id, mapping.from)) moves.set(`${target.t}|${jcs(target.from)}`, mapping.id);
    }
  }
  const named = predictionOnly || !entry.intent.cmd ? []
    : [...references.ofCommand(scope, entry.intent.cmd), ...references.ofCommand(scope, entry.intent.cmd, 'creation')];
  for (const group of predictionOnly ? predictionsOf(entry) : effectsOf(entry)) {
    for (const delta of group.d) references.remapRecord(group.scope, delta, map);
  }
  for (const effect of entry.acceptedEffects ?? []) for (const row of effect.rows) references.remapRecord(effect.scope, row, map);
  if (!predictionOnly) {
    for (const guard of entry.intent.guard ?? []) references.remapRecord(scope, guard, map);
    if (entry.baseTexts) {
      entry.baseTexts = Object.fromEntries(Object.entries(entry.baseTexts).map(([key, text]) => {
        const [t, id, field] = JSON.parse(key);
        const record = { t, id };
        references.remapRecord(scope, record, map);
        return [baseTextKey(t, record.id, field), text];
      }));
    }
    if (entry.intent.cmd) references.remapCommand(scope, entry.intent.cmd, map, moves);
    const renamed = (t, id) => (registry.type(t)?.idSpace === 'global' ? map.globalTarget(t, id) : map.scopedTarget(map.scope(scope), t, id)) ?? id;
    for (const target of entry.writeTargets ?? []) {
      const moved = moves.get(`${target.t}|${jcs(target.from)}`);
      const argued = moved !== undefined && named.some((ref) => ref.t === target.t && sameJson(ref.id, target.from));
      target.from = argued ? structuredClone(moved) : structuredClone(renamed(target.t, target.from));
      target.id = structuredClone(renamed(target.t, target.id));
    }
  }
  if (map.governors.size === 0) return;
  if (!predictionOnly) entry.intent.scope = entry.scope = map.scope(entry.scope);
  for (const projection of entry.predictions ?? []) projection.scope = map.scope(projection.scope);
  for (const effect of entry.acceptedEffects ?? []) effect.scope = map.scope(effect.scope);
  mergePredictions(entry);
}

const isEnded = (replica, entry) => replica.entry(entry.localId) !== entry;

// §7.7 write map: an ok result's map applies in the result's transaction. Its target-merged refusals are
// read first, from the queue as it stood; then the map renames every queued entry at once; then each
// mapped record's born, predicted registers and retained target follow.
export function applyWriteMap(replica, ctx, command, write) {
  if (command.predictions) return applyScopedWriteMap(replica, ctx, command, write);
  const { registry } = ctx;
  const retained = command.writeTargets !== undefined;
  const targets = command.writeTargets ??= [];
  const items = write.map((w) => {
    const source = w.from ?? w.id;
    return { w, source, previous: targets.find((target) => target.t === w.t && sameJson(target.from, source)) };
  });
  for (const { w, source, previous } of items) {
    if (previous || !retained || w.born === undefined) continue;
    const predicted = (command.predict ?? []).filter((delta) => delta.t === w.t);
    for (const entry of laterUnacked(replica, command).filter(isQueued)) {
      if (isEnded(replica, entry)) continue;
      const unmapped = (entry.intent.d ?? []).some((delta) => delta.t === w.t && delta.life?.[0] === 'dead'
        && !sameJson(delta.id, source) && !sameJson(delta.id, w.id)
        && (predicted.length === 0 || predicted.some((known) => sameJson(known.id, delta.id))));
      if (unmapped) refuseEntry(replica, ctx, entry, 'target-merged', { code: 'target-merged' });
    }
  }
  for (const { w, previous } of items) {
    if (previous || w.from === undefined) continue;
    for (const entry of replica.entries().filter(isQueued)) {
      if (isEnded(replica, entry)) continue;
      const deletesTarget = (entry.intent.d ?? []).some((delta) => delta.t === w.t && sameJson(delta.id, w.from) && delta.life?.[0] === 'dead');
      if (deletesTarget) refuseEntry(replica, ctx, entry, 'target-merged', { code: 'target-merged' });
    }
  }
  const joins = items.filter(({ w, previous }) => !previous && w.from !== undefined).map(({ w }) => ({ t: w.t, from: w.from, id: w.id, scope: command.scope }));
  const replayed = items.filter(({ previous }) => previous).map(({ w, previous }) => ({ t: w.t, from: previous.id, id: w.id, scope: command.scope }));
  const later = new Set(laterUnacked(replica, command));
  for (const entry of replica.entries().filter(isQueued)) {
    const mappings = later.has(entry) ? [...joins, ...replayed] : joins;
    if (mappings.length) rewriteEntry(registry, entry, new RecordMap(registry, mappings), { replayed: later.has(entry) ? replayed : [] });
  }
  if (joins.length || replayed.length) remapJournal(registry, replica, new RecordMap(registry, [...joins, ...replayed]));
  const moved = [...joins, ...replayed.filter(({ from, id }) => !sameJson(from, id))];
  const own = new RecordMap(registry, moved);
  for (const delta of command.predict ?? []) registry.references.remapRecord(command.scope, delta, own);
  rewriteDeviceRows(replica, ctx, command, moved);

  for (const { w, source, previous } of items) {
    if (previous?.born !== undefined && w.born !== undefined && previous.born !== w.born) {
      for (const entry of laterUnacked(replica, command)) {
        for (const delta of effectsOf(entry).filter(({ scope }) => scope === command.scope).flatMap(({ d }) => d)) {
          if (delta.t !== w.t || !sameJson(delta.id, w.id)) continue;
          if (delta.born === previous.born) delta.born = w.born;
          if (delta.life?.[1] === previous.born) delta.life[1] = w.born;
        }
      }
    }
    for (const delta of command.predict ?? []) {
      if (delta.t !== w.t || !sameJson(delta.id, w.id)) continue;
      for (const [name, stamp] of Object.entries(w.f ?? {})) moveRegister(replica, command, command.scope, delta, name, stamp);
      if (w.born !== undefined) moveRegister(replica, command, command.scope, delta, 'life', w.born);
    }
    const target = previous ?? { t: w.t, from: structuredClone(source), id: structuredClone(w.id) };
    target.id = structuredClone(w.id);
    if (w.born !== undefined) target.born = w.born;
    if (!previous) targets.push(target);
  }

  const mapped = write.flatMap((w) => [...(w.born !== undefined ? [w.born] : []), ...Object.values(w.f ?? {})]);
  replica.observe(mapped);
  replica.raiseAdmittedHigh(mapped);
  const physNow = ctx.deviceNow + replica.meta.serverOffsetMs;
  const clock = new Clock(replica.meta.hlc, ctx.actor, () => physNow);
  for (const entry of replica.entries().filter(isQueued)) {
    const named = [];
    for (const delta of effectsOf(entry).filter(({ scope }) => scope === command.scope).flatMap(({ d }) => d)) {
      for (const w of write) {
        if (delta.t !== w.t || !sameJson(delta.id, w.id)) continue;
        for (const name of Object.keys(w.f ?? {})) if (delta.f?.[name]) named.push([delta, name]);
        if (w.born !== undefined && delta.life) named.push([delta, 'life']);
      }
    }
    if (named.length === 0) continue;
    const n = clock.tick();
    for (const [delta, register] of named) moveRegister(replica, entry, command.scope, delta, register, n);
    replica.meta.hlcHigh = Stamp.max(replica.meta.hlcHigh, n);
  }
  replica.meta.hlc = clock.pair;
}

function applyScopedWriteMap(replica, ctx, command, write) {
  const { registry } = ctx;
  const retained = command.writeTargets !== undefined;
  const targets = command.writeTargets ??= [];
  const items = write.map((item) => {
    const source = item.from ?? item.id;
    const previous = targets.find((target) => target.t === item.t && sameJson(target.from, source));
    return { item, source, previous, from: previous?.id ?? source };
  });
  for (const { item, source, previous, from } of items) {
    for (const entry of laterUnacked(replica, command).filter(isQueued)) {
      if (isEnded(replica, entry)) continue;
      const deletes = entry.scope === command.scope && (entry.intent.d ?? []).some((delta) => delta.t === item.t && delta.life?.[0] === 'dead'
        && (!previous && item.from !== undefined && sameJson(delta.id, from)
          || retained && !previous && item.born !== undefined && !sameJson(delta.id, source) && !sameJson(delta.id, item.id)));
      if (deletes) refuseEntry(replica, ctx, entry, 'target-merged', { code: 'target-merged' });
    }
  }
  const moved = items.filter(({ item, from }) => !sameJson(from, item.id));
  const mappings = moved.map(({ item, from }) => ({ t: item.t, from, id: item.id, scope: command.scope }));
  const replayed = moved.filter(({ previous }) => previous).map(({ item, from }) => ({ t: item.t, from, id: item.id, scope: command.scope }));
  if (mappings.length) {
    const map = new RecordMap(registry, mappings);
    for (const entry of laterUnacked(replica, command).filter(isQueued)) rewriteEntry(registry, entry, map, { replayed });
    rewriteEntry(registry, command, map, { predictionOnly: true });
    remapJournal(registry, replica, map);
    rewriteDeviceRows(replica, ctx, command, mappings);
  }
  for (const { item, source, previous } of items) {
    if (previous?.born !== undefined && item.born !== undefined && previous.born !== item.born) {
      for (const entry of laterUnacked(replica, command).filter(isQueued)) for (const group of effectsOf(entry)) {
        if (group.scope !== command.scope) continue;
        for (const delta of group.d) {
          if (delta.t !== item.t || !sameJson(delta.id, item.id)) continue;
          if (delta.born === previous.born) delta.born = item.born;
          if (delta.life?.[1] === previous.born) delta.life[1] = item.born;
        }
      }
    }
    const target = previous ?? { t: item.t, from: structuredClone(source), id: structuredClone(item.id) };
    target.id = structuredClone(item.id);
    if (item.born !== undefined) target.born = item.born;
    if (!previous) targets.push(target);
  }
}

// §7.7 write map step 1's product hooks: each id a command's write map moved (`mappings`, none to itself), renamed in
// the device rows of the command's product, and alike in the rows its acts and cancellations journal, so an Undo still
// finds the row it takes back (§7.3 Device rows). First each value, through
// `ctx.rewriteDeviceValue(product, key, value, type, from, to)`; a hook that answers nothing leaves the value as it was.
// Then each key, through `ctx.renameDeviceKey(product, key, type, from, to)`: the key the row is kept under, its own to
// keep it, another to move it, null to drop it. Rows move in the order of their old keys. A row that moves onto a key a
// row holds is merged into it, through `ctx.mergeDeviceRow(product, key, kept, moved)`, and without that hook the row
// there stays as it was. A row dropped or merged takes its journaled rows with it, and every other journaled row follows
// its key. A key the product declares no row for is the hook's bug. A context with no hook renames nothing.
function rewriteDeviceRows(replica, ctx, command, mappings) {
  const { registry, rewriteDeviceValue, renameDeviceKey, mergeDeviceRow } = ctx;
  const product = registry.productOfRef(command.scope);
  if (!product) return;
  const journaled = () => [...replica.journal, ...replica.cancellations].filter((each) => each.local?.some((row) => row.product === product));
  const declared = (key) => Object.values(registry.products[product]?.device ?? {}).some((row) => new RegExp(row.keyPattern, 'u').test(key));
  for (const { t, from, id } of mappings) {
    if (rewriteDeviceValue) {
      const rewritten = (key, value) => {
        if (value === null || value === undefined) return value;
        const next = rewriteDeviceValue(product, key, structuredClone(value), t, from, id);
        return next === undefined ? value : next;
      };
      const rows = replica.device[product] ?? {};
      for (const [key, value] of Object.entries(rows)) {
        const next = rewritten(key, value);
        if (!sameJson(next, value)) rows[key] = next;
      }
      for (const each of journaled()) {
        for (const row of each.local.filter((row) => row.product === product)) {
          row.before = rewritten(row.key, row.before);
          row.written = rewritten(row.key, row.written);
        }
      }
    }
    if (renameDeviceKey) {
      const rows = replica.device[product] ?? {};
      const keys = [...new Set([...Object.keys(rows), ...journaled().flatMap((each) => each.local.filter((row) => row.product === product).map((row) => row.key))])].sort();
      const renamed = new Map(keys.map((key) => {
        const next = renameDeviceKey(product, key, t, from, id);
        if (next !== undefined && next !== null && next !== key && !declared(next)) {
          throw new DeviceHookError(`a joined id renamed a device row of ${product} to a key it declares no row for`);
        }
        return [key, next === undefined ? key : next];
      }));
      const moves = keys.filter((key) => Object.hasOwn(rows, key) && renamed.get(key) !== key).map((key) => ({ key, next: renamed.get(key), value: rows[key] }));
      for (const { key } of moves) delete rows[key];
      const lost = new Set();
      for (const { key, next, value } of moves) {
        if (next !== null && !Object.hasOwn(rows, next)) rows[next] = value;
        else {
          if (next !== null && mergeDeviceRow) rows[next] = mergeDeviceRow(product, next, structuredClone(rows[next]), structuredClone(value)) ?? rows[next];
          lost.add(key);
        }
      }
      for (const each of journaled()) {
        const local = each.local.flatMap((row) => {
          if (row.product !== product) return [row];
          const next = renamed.get(row.key);
          return next === null || lost.has(row.key) ? [] : [{ ...row, key: next }];
        });
        if (local.length) each.local = local;
        else delete each.local;
      }
    }
  }
}

// The scopes a command's write map joined to another governing record's: those its retained targets of a governing type
// whose id moved govern.
export function joinedScopes(registry, command) {
  return new Set((command.writeTargets ?? []).filter((target) => !sameJson(target.from, target.id))
    .flatMap((target) => registry.governedScopes(target.t, target.id)));
}

// §7.7 joined predictions: the records an acked command predicted creating in a scope its write map joined to another
// governing record's (a retained target of a governing type whose id moved), which no receipt stamped. The server
// created none of them, so their predicted borns name no incarnation it holds, until a pull of that scope shows which
// one does. Answers `{scope, delta}` for each, while its projection is uncovered.
export function joinedPredictions(registry, command) {
  if (command.state !== 'acked' || !command.predictions) return [];
  const joined = joinedScopes(registry, command);
  return command.predictions.filter((projection) => !projection.covered && joined.has(projection.scope)).flatMap(({ scope, d }) => {
    const rows = command.acceptedEffects?.find((effect) => effect.scope === scope)?.rows ?? [];
    const stamped = (delta) => rows.some((row) => row.t === delta.t && sameJson(row.id, delta.id) && row.slots.some(({ slot }) => slot.kind === 'born'));
    return d.filter((delta) => delta.born !== undefined && delta.life?.[0] === 'alive' && delta.life[1] === delta.born && !stamped(delta))
      .map((delta) => ({ scope, delta }));
  });
}

// §7.5 step 2: a pull covers `scope`, a joined projection of `command`. Each record the command predicted there takes,
// in the queued entries after it that carry its predicted born, the identity the scope gives it: the born of its
// confirmed row, or, dead, of its spent id (which then meets record-dead, as a write to a record deleted elsewhere
// does). With neither, the first such delta becomes the record's create at its entry's stamp, the prediction's values
// under its own, and the later ones carry that create's born.
export function rebaseJoined(replica, registry, command, scope) {
  for (const { delta: predicted } of joinedPredictions(registry, command).filter((item) => item.scope === scope)) {
    const unknown = predicted.born;
    let born = replica.confirmedRow(scope, predicted.t, predicted.id)?.born ?? replica.spentBorn(scope, predicted.t, predicted.id);
    for (const entry of laterUnacked(replica, command).filter(isQueued)) {
      for (const delta of effectsOf(entry).filter((group) => group.scope === scope).flatMap(({ d }) => d)) {
        if (delta.t !== predicted.t || !sameJson(delta.id, predicted.id) || (delta.born !== unknown && delta.life?.[1] !== unknown)) continue;
        if (born === undefined) {
          born = entry.stamp;
          const values = Object.fromEntries(Object.entries(predicted.f ?? {}).map(([name, [value]]) => [name, [structuredClone(value), born]]));
          delta.f = { ...values, ...delta.f };
          delta.born = born;
          delta.life = ['alive', born];
          continue;
        }
        if (delta.born === unknown) delta.born = born;
        if (delta.life?.[1] === unknown) delta.life = [delta.life[0], born];
      }
    }
  }
}

// The receipt's accepted versions reach what the command wrote at its own stamps: its predictions move
// to them, and what later queued entries carry of its ordinary deltas, of its predictions and, on a
// replay, of its previous receipt follows them. The numbered ordinary deltas themselves never change;
// views draw them at these versions (effectsOf). Later queued writes of a versioned register reclock.
export function applyAcceptedVersions(replica, ctx, command, effects, previous = []) {
  const stamps = effects.flatMap(({ rows }) => rows.flatMap(({ slots }) => slots.filter(({ version }) => version.kind === 'stamp').map(({ version }) => version.stamp)));
  replica.observe(stamps);
  replica.raiseAdmittedHigh(stamps);
  const later = laterUnacked(replica, command).filter(isQueued);
  const own = new Map(later.map((entry) => [entry, effectsOf(entry).flatMap(({ scope, d }) => d.flatMap((delta) => {
    const row = effects.find((effect) => effect.scope === scope)?.rows.find((row) => row.t === delta.t && sameJson(row.id, delta.id));
    return (row?.slots ?? []).flatMap(({ slot }) => {
      const register = slot.kind === 'life' ? 'life' : slot.kind === 'field' ? slot.name : null;
      const stamp = register === 'life' ? delta.life?.[1] : delta.f?.[register]?.[1];
      return stamp !== undefined && Stamp.compare(stamp, entry.stamp) >= 0 ? [{ delta, register, scope }] : [];
    });
  }))]));
  const stampIn = (delta, slot) => slot.kind === 'born' ? delta.born : slot.kind === 'life' ? delta.life?.[1] : delta.f?.[slot.name]?.[1];
  for (const { scope, rows } of effects) for (const row of rows) {
    const matches = (delta) => delta.t === row.t && sameJson(delta.id, row.id);
    const ordinary = scope === command.scope ? (command.intent.d ?? []).filter(matches) : [];
    const predicted = predictionsOf(command).filter((group) => group.scope === scope).flatMap(({ d }) => d).filter(matches);
    const prior = previous.find((effect) => effect.scope === scope)?.rows.find(matches)?.slots ?? [];
    for (const { slot, version } of row.slots) {
      if (version.kind !== 'stamp') continue;
      const n = version.stamp;
      const register = slot.kind === 'field' ? slot.name : 'life';
      const follow = (o) => {
        if (o !== undefined && o !== n) followRegister(replica, command, scope, row, register, o, n, { createsRecord: slot.kind === 'born', queuedOnly: true });
      };
      const before = prior.find((item) => item.slot.kind === slot.kind && item.slot.name === slot.name)?.version;
      if (before?.kind === 'stamp') follow(before.stamp);
      for (const delta of ordinary) follow(stampIn(delta, slot));
      for (const delta of predicted) {
        if (slot.kind !== 'born') moveRegister(replica, command, scope, delta, register, n, true);
        else if (delta.born !== undefined) {
          const old = delta.born;
          delta.born = n;
          if (delta.life?.[0] === 'alive' && delta.life[1] === old) delta.life = ['alive', n];
          follow(old);
        }
      }
    }
  }
  const clock = new Clock(replica.meta.hlc, ctx.actor, () => ctx.deviceNow + replica.meta.serverOffsetMs);
  for (const entry of later) {
    const named = own.get(entry);
    if (!named.length) continue;
    const stamp = clock.tick();
    for (const { delta, register, scope } of named) moveRegister(replica, entry, scope, delta, register, stamp, true);
    replica.meta.hlcHigh = Stamp.max(replica.meta.hlcHigh, stamp);
  }
  replica.meta.hlc = clock.pair;
}
