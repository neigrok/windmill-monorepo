// Roadmap on the device's copy as the account changes (roadmap-on-the-engine.md §5 Signed out, flow 50, Roadmap
// Coach 10.4): the words of the shell's sign-in question, Add or Discard, where the account already holds roadmaps, and
// of its sign-out question, Keep or Discard, where every unsent change is roadmap's. Flow 50's sign-in question and its
// sign-out question name every roadmap their Discard takes; where the signed-out work holds Coach's conversations, 10.4's
// sign-in question names none and counts the roadmaps, the conversations and the changes to another's roadmaps its
// Discard takes. Asked with another product's work, roadmap's is counted kind by kind in the shell's words. Either way a
// Discard covers exactly the work its question told (engine.md §7.10). Then what the browser kept beside the roadmaps a
// sign-in's Discard takes; and what an explicit sign-out, an account replacement and an account closure take from the
// browser: every replica's landing notes, a dormant one's included, the told notice ids, and what the browser kept of
// every roadmap but the anonymous ones. The route table hands these to the shell.

import { effectsOf } from '../../../../packages/api-contract/sync/reference/client/projections.js';
import { Id } from '../../platform/domain-kit/entities.js';
import { ActionRunner, EngineReplica } from '../../platform/domain-kit/runner.js';
import { FixedZone } from '../../platform/domain-kit/time.js';
import { FORMAT_LOCALE } from '../../platform/i18n/index.js';
import { track as beacon } from '../../telemetry/beacon.js';
import { countBucket } from '../../telemetry/countBucket.js';
import { CoachThread } from './domain/conversation.js';
import { Roadmap, RoadmapMeta } from './domain/roadmaps.js';
import { HeldRecord, RoadmapScopes } from './domain/roadmapRules.js';
import { RoadmapNames } from './kept/KeptChanges.js';
import { FoldedFolders } from './folders/FoldedFolders.js';
import { heldActs } from './identity/heldActs.js';
import { forgetToldNotices } from './kept/toldNotices.js';
import { forgetShareResidue, forgetTreeResidue } from './persistence/deviceResidue.js';
import { t } from './i18n/index.js';

const META = new Id('meta', RoadmapMeta);
const SIGN_IN_STEPS = new Set(['shown', 'add', 'discard', 'cancel']);
const SIGN_OUT_STEPS = new Set(['shown', 'keep', 'discard', 'cancel']);

const runnerOf = (engine) => new ActionRunner(new EngineReplica(engine), engine.registry, new FixedZone(0));

// The active replica's entries a question pins (`counted`), in the order the device committed them.
function entriesOf(engine, counted) {
  const pinned = new Set(counted);
  return engine.device.activeReplica.entries().filter((entry) => pinned.has(entry.localId));
}

// The roadmaps an entry writes: those whose tree scope or overlay it writes, and those whose record in the person's list it
// writes.
function roadmapsWrittenBy(entry) {
  return effectsOf(entry).flatMap(({ scope, d }) => (scope === RoadmapScopes.account
    ? d.filter((delta) => delta.t === Roadmap.type).map((delta) => String(delta.id))
    : [RoadmapNames.roadmapOf(scope)].filter(Boolean)));
}

// How many changes the entries hold. A change is one act of the person's: every entry the act commits carries its
// gesture's id, so making a roadmap, which writes its record and its first words, is one change, and so is a gesture
// composed over several scopes.
const changesIn = (entries) => new Set(entries.map((entry) => entry.gestureId)).size;

// One roadmap some of the device's queued entries change: the root of its branch, its name as the active replica holds
// it, whether it stands in that replica's list (`listed`) or stood there and was deleted (`deleted`), and how many of the
// person's changes change it. One in neither is another person's.
export class ChangedRoadmap {
  constructor({ root, name, listed, deleted, changes }) {
    this.root = root;
    this.name = name;
    this.listed = listed;
    this.deleted = deleted;
    this.changes = changes;
    Object.freeze(this);
  }

  // The roadmaps the entries a question pins change (`counted`, their local ids), each by the root of its branch, in
  // the order the device first changed it. An entry changes the roadmaps whose tree scope or overlay it writes, and
  // those whose record in the person's list it writes; a subtree's change is its root's. Each is named as the active
  // replica holds it, and only so: the browser never names a roadmap from another replica or from the server.
  static of(engine, counted) {
    const runner = runnerOf(engine);
    const parents = new Map(runner.read(RoadmapScopes.account, (read) => read.repository(Roadmap).all('drawn'))
      .map((roadmap) => [roadmap.id.record, roadmap.parent?.tree ?? null]));
    const rootOf = (tree) => {
      const path = [tree];
      for (let parent = parents.get(tree); parent && !path.includes(parent); parent = parents.get(parent)) path.push(parent);
      return path.at(-1);
    };
    const changes = new Map();
    for (const entry of entriesOf(engine, counted)) {
      for (const root of roadmapsWrittenBy(entry).map(rootOf)) changes.set(root, (changes.get(root) ?? new Set()).add(entry.gestureId));
    }
    return [...changes].map(([root, gestures]) => new ChangedRoadmap({
      root,
      name: ChangedRoadmap.nameOf(runner, root),
      listed: parents.has(root),
      deleted: runner.read(RoadmapScopes.account, (read) => HeldRecord.read(read.repository(Roadmap), new Id(root, Roadmap))).absent,
      changes: gestures.size,
    }));
  }

  static nameOf(runner, tree) {
    return runner.read(RoadmapScopes.tree(tree), (read) => read.repository(RoadmapMeta).find(META, 'drawn')?.title.trim()) || t('roadmap.common.untitled');
  }
}

const formatted = (count) => new Intl.NumberFormat(FORMAT_LOCALE).format(count);

// A roadmap the question names by its changes: "{name} · N changes".
const changedRow = (name, changes) => t('roadmap.accountChoice.changedRoadmap', { name, count: changes, shown: formatted(changes) });

// How many Coach conversations the work a question pins (`counted`) makes that still stand: those its entries write that
// the active replica draws. One made and deleted here is not counted, as a roadmap made and deleted is not named.
function conversationsOf(engine, counted) {
  const written = new Set(entriesOf(engine, counted).flatMap((entry) => effectsOf(entry).flatMap(({ scope, d }) => (scope === RoadmapScopes.account
    ? d.filter((delta) => delta.t === CoachThread.type).map((delta) => String(delta.id))
    : []))));
  return runnerOf(engine).read(RoadmapScopes.account, (read) => read.repository(CoachThread).all('drawn').filter((thread) => written.has(thread.id.record)).length);
}

// The engine adds without asking the roadmap work that changes no roadmap the signed-out list holds: the question would
// name only roadmaps the person does not own, and their changes join the account, with every conversation the work holds.
export function adoptionAnswer(engine, due) {
  return ChangedRoadmap.of(engine, due.counted).some((roadmap) => roadmap.listed) ? null : 'add';
}

// The roadmap work a sign-in question counts (`counted`), as this browser showed it: the browser's own roadmaps it changes,
// another's by the changes to them, and Coach's conversations. A roadmap the person made and deleted here is in none:
// added or discarded, it stays deleted. `trees` is every roadmap the work writes, a deleted one among them.
class SignedOutWork {
  constructor({ roadmaps, conversations, trees }) {
    this.roadmaps = roadmaps;
    this.own = roadmaps.filter((roadmap) => roadmap.listed);
    this.others = roadmaps.filter((roadmap) => !roadmap.listed);
    this.changes = this.others.reduce((sum, roadmap) => sum + roadmap.changes, 0);
    this.conversations = conversations;
    this.trees = trees;
    Object.freeze(this);
  }

  static of(engine, counted) {
    return new SignedOutWork({
      roadmaps: ChangedRoadmap.of(engine, counted).filter((roadmap) => !roadmap.deleted),
      conversations: conversationsOf(engine, counted),
      trees: new Set(entriesOf(engine, counted).flatMap(roadmapsWrittenBy)),
    });
  }

  // How much it holds of each kind it holds any of: the browser's own roadmaps and another's by name beside their count.
  kinds() {
    const names = (roadmaps) => roadmaps.map((roadmap) => roadmap.name).join(' · ');
    return [
      this.own.length > 0 && { label: t('roadmap.accountChoice.roadmaps', { count: this.own.length, shown: formatted(this.own.length) }), detail: names(this.own) },
      this.conversations > 0 && { label: t('roadmap.accountChoice.conversations', { count: this.conversations, shown: formatted(this.conversations) }) },
      this.changes > 0 && { label: t('roadmap.accountChoice.changes', { count: this.changes, shown: formatted(this.changes) }), detail: names(this.others) },
    ].filter(Boolean);
  }

  // The person's steps through the question are told with its counts, and a Discard takes what the browser kept beside the
  // roadmaps it takes.
  told(engine, track) {
    return (step) => {
      if (SIGN_IN_STEPS.has(step)) track('roadmap_signin', { step, roadmaps: countBucket(this.own.length), conversations: countBucket(this.conversations) });
      if (step === 'discard') forgetTaken(engine, this.trees);
    };
  }
}

// Add your roadmaps? (50.01, 50.03): every roadmap the signed-out work changes, as its Discard takes all of it: the
// browser's own roadmaps by name, and another's roadmap by its changes. Where the work holds Coach's conversations it is
// Add to your account? (10.4) instead, which counts what its Discard takes in one sentence: the browser's own roadmaps, the
// conversations, and the changes to another's roadmaps.
export function signInWords(engine, due, track = beacon) {
  const work = SignedOutWork.of(engine, due.counted);
  return { ...(work.conversations > 0 ? countedWords(work) : namedWords(work)), onStep: work.told(engine, track) };
}

// Roadmap's part of a sign-in question that counts another product's work too (consistency 7d), kind by kind. Work that
// comes to none of its kinds, a roadmap made and deleted, is counted by its changes, as gym's is.
export function signInWork(engine, due, track = beacon) {
  const work = SignedOutWork.of(engine, due.counted);
  const onStep = work.told(engine, track);
  const items = work.kinds();
  if (items.length) return { items, total: work.own.length + work.conversations + work.changes, onStep };

  const changes = changesIn(entriesOf(engine, due.counted));
  return { items: [{ label: t('roadmap.accountChoice.changes', { count: changes, shown: formatted(changes) }) }], total: changes, onStep };
}

// Flow 50's words: the browser's own roadmaps by name, and another's by its changes.
function namedWords({ roadmaps, own }) {
  const count = own.length;
  return {
    title: t('roadmap.accountChoice.addTitle'),
    lead: t('roadmap.accountChoice.addLead', { count, shown: formatted(count) }),
    items: roadmaps.map((roadmap) => (roadmap.listed ? roadmap.name : changedRow(roadmap.name, roadmap.changes))),
    note: t('roadmap.accountChoice.addNote', { count }),
  };
}

// 10.4's words, the Shell's question (iOS 23i) with this browser for this phone: how many of the browser's own roadmaps,
// how many conversations, and how many changes to another's roadmaps, in one sentence and again in the Discard that asks
// once more. The work always counts a roadmap and a conversation, so it is "them".
function countedWords(signedOut) {
  const work = new Intl.ListFormat(FORMAT_LOCALE, { type: 'conjunction' }).format(signedOut.kinds().map(({ label }) => label));
  return {
    title: t('roadmap.accountChoice.addWorkTitle'),
    lead: t('roadmap.accountChoice.addWorkLead', { work }),
    items: [],
    note: null,
    discard: { title: t('roadmap.accountChoice.discardWorkTitle', { work }), body: t('roadmap.accountChoice.discardWorkBody') },
  };
}

// Once the replica is bound, what the browser kept beside each roadmap of `trees` that it does not hold goes (its legend,
// its ledgers, the last place on it): a Discard took them. An Add moved them into the account's replica, and a sign-in
// cancelled leaves them in the anon one, so neither loses anything, whenever this runs. A tab that closes first leaves it
// to the next sign-out.
function forgetTaken(engine, trees) {
  const stop = engine.observeEngine(() => {
    if (engine.getSnapshot().state !== 'bound') return;
    stop();
    const listed = runnerOf(engine).read(RoadmapScopes.account, (read) => read.repository(Roadmap).all('drawn').map((roadmap) => String(roadmap.id.record)));
    const held = new Set([...anonReplicaTrees(engine), ...listed]);
    forgetTreeResidue((tree) => trees.has(tree) && !held.has(tree));
  });
}

// Keep unsent changes? (50.02, 50.04), where every entry the sign-out question counts is roadmap's: how many changes, and
// each roadmap they change with how many change it. A question that counts nothing keeps the shell's words.
export function signOutWords(engine, question, track = beacon) {
  const entries = entriesOf(engine, question.counted);
  if (!entries.length || entries.length !== question.counted.length) return null;

  const roadmaps = ChangedRoadmap.of(engine, question.counted);
  if (!roadmaps.length) return null;

  const count = changesIn(entries);
  const asked = countBucket(count);
  return {
    title: t('roadmap.accountChoice.keepTitle'),
    lead: t('roadmap.accountChoice.keepLead', { count, shown: formatted(count) }),
    items: roadmaps.map((roadmap) => changedRow(roadmap.name, roadmap.changes)),
    note: t('roadmap.accountChoice.keepNote', { count }),
    onStep: (step) => {
      if (SIGN_OUT_STEPS.has(step)) track('roadmap_signout', { step, changes: asked });
    },
  };
}

// The roadmaps the anon replica holds: its own and those it reads.
function anonReplicaTrees(engine) {
  const { scopes, records } = engine?.anonymousRecords() ?? { scopes: [], records: [] };
  return new Set([
    ...records.filter((record) => record.scope === RoadmapScopes.account && record.t === Roadmap.type).map((record) => String(record.id)),
    ...scopes.map((scope) => RoadmapNames.roadmapOf(scope)).filter(Boolean),
  ]);
}

// An explicit sign-out, an account replacement or an account closure, Keep or Discard: every replica's landing notes
// and its rows saying it made a roadmap go, as the account's copy of what they name may go with the seat and be pulled
// again whole; the told notices go, and so does what the browser kept of every roadmap but the anonymous ones, which
// stay with whoever is at the browser next (the legend, the ledgers, the last place, what sharing left, which folders
// stood folded, and the acts still offered an Undo). This runs again at the next start where it was cut short.
export async function forgetReplicaRoom(engine) {
  forgetToldNotices();
  forgetShareResidue();
  new FoldedFolders().forget();
  heldActs.forget();
  const anonymous = anonReplicaTrees(engine);
  forgetTreeResidue((tree) => !anonymous.has(tree));
  if (!engine) return;

  await engine.dropDeviceRows('roadmap', 'landing');
  await engine.dropDeviceRows('roadmap', 'made');
}
