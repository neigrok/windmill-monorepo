// The room's reading of a roadmap from the device's copy, behind the switch the route table reads (roadmap-on-the-engine.md
// §5, §8.4). As the room opens it subscribes the roadmap's tree scope, and with it the account's overlay of it (E-3); a
// roadmap someone else owns, the demo among them, is read with each roadmap above it, each subscribed the same way. It
// observes the account's list (`self/roadmap`) and every scope the domain reads the roadmap through, opens from what the
// device holds without waiting on the network, follows each change, and drops every scope it subscribed when the room
// leaves. On the person's own roadmap it is the room's write door too: the domain's actions on the kit's runner, through
// the room's session (`ReplicaSession`); and it reads, and clears once said, what the device tells of the person's own
// changes that met another device's (§6), and lets that note go whole when it finds the roadmap gone.

import { Fields } from '../../../platform/domain-kit/entities.js';
import { ActionRunner, EngineReplica } from '../../../platform/domain-kit/runner.js';
import { track as beacon } from '../../../telemetry/beacon.js';
import { stagedMarks } from '../demo/demoStage.js';
import { ClearLanding, landingOf } from '../domain/landing.js';
import { Folder, Roadmap, RoadmapMeta } from '../domain/roadmaps.js';
import { RoadmapScopes } from '../domain/roadmapRules.js';
import { HttpTreeRepository } from '../persistence/HttpTreeRepository.js';
import { registry } from '../registry.js';
import { reportRoadmapFailure } from '../reportFailure.js';
import { HeldRoadmap, ReplicaRoadmap } from './ReplicaRoadmap.js';
import { OPENING_MARKS } from './openingMarks.js';
import { ReplicaSession } from './ReplicaSession.js';

// How long a room that holds no whole copy of its roadmap waits on the engine to stand, and on the server from one answer
// to the next, before it says it could not load the roadmap.
export const FIRST_COPY_MS = 10_000;

const opened = (read) => {
  performance.mark(OPENING_MARKS.read);
  return read;
};

// The person's own zone, as the device keeps it, for the moments the domain's actions read.
export const DEVICE_ZONE = { offsetSeconds: (instant) => -new Date(instant.ms).getTimezoneOffset() * 60 };

// Why a room's roadmap cannot be shown, as the room tells it once a visit (`roadmap_load`): the device's copy could not
// open, or did not open within the bound; the device, having its answer, holds no roadmap the person may read at the
// address; or no answer came.
export const UNSHOWN = Object.freeze(['unkept', 'unopened', 'missing', 'unanswered']);

// The engine the shell opens for this document, once it stands for the person whose device it is: `{ engine }`, or
// `{ unshown }` saying why there is none to read or write through: `unkept` where it could not open, as in a browser that
// keeps nothing, which is not supported (web-device-parity §7), and `unopened` where it did not stand within the
// bound or the caller stopped waiting. An engine that holds the browser's anonymous replica stands once the shell has said
// whether someone is signed in (`signedIn`, null before), as a signed-in person's first visit holds that replica until the
// engine binds their account; where the shell has not said within the bound, it stands as it is, so the device's own copy
// opens without the network. A `bound` of null waits for as long as the caller does.
export function standingEngine(session, signal, timers = globalThis, bound = FIRST_COPY_MS) {
  return new Promise((resolve) => {
    const check = () => {
      const { engine, ready, error, signedIn } = session.getSnapshot();
      if (ready && engine && (signedIn !== null || engine.getSnapshot().state === 'bound')) finish({ engine });
      else if (error) finish({ unshown: 'unkept' });
    };
    const finish = (answer) => {
      stop();
      timers.clearTimeout(timer);
      signal.removeEventListener('abort', abort);
      resolve(answer);
    };
    const abort = () => finish({ unshown: 'unopened' });
    const expire = () => {
      const { engine, ready } = session.getSnapshot();
      finish(ready && engine ? { engine } : { unshown: 'unopened' });
    };
    const timer = bound === null ? null : timers.setTimeout(expire, bound);
    const stop = session.subscribe(check);
    signal.addEventListener('abort', abort, { once: true });
    check();
  });
}

export class ReplicaReading {
  // `room` holds the handles the room's writes reach for; `say` shows the room's toast; `toldRef` is the visit's note that
  // it has told why its roadmap cannot be shown, and `reported` the static names of the server's reads of the roadmap that
  // failed and reported in the visit, which every reading a sign-in or Try again runs in it shares, so each reports once a
  // visit. The reading asks the server about its roadmap only where the server holds it (`served`, as `read` learns it), so
  // each such read reports as a server tree's does. A reading of no roadmap (`treeId` null) reads the person's roadmaps
  // alone, and asks the server nothing. `demo` reads the sample roadmap at `#/demo` as every visitor reads it, a reader of
  // someone else's roadmap whoever's list holds it, showing the demo's staged marks (`stagedMarks`) where a reader is shown
  // its owner's.
  constructor({ treeId, demo = false, room = null, say = () => {}, session, timers = globalThis, report = reportRoadmapFailure, track = beacon,
    toldRef = { current: false }, reported = new Set(), repository = treeId === null ? null : new HttpTreeRepository({ treeId,
      reportFailure: (operation, ...details) => {
        if (reported.has(operation)) return;
        reported.add(operation);
        report(operation, ...details);
      } }) }) {
    this.treeId = treeId;
    this.demo = demo;
    this.scope = treeId === null ? null : RoadmapScopes.tree(treeId);
    this.room = room;
    this.say = say;
    this.session = session;
    this.timers = timers;
    this.report = report;
    this.track = track;
    this.toldRef = toldRef;
    this.repository = repository;
    // The room's status line reads this reading as it reads roadmap's own session; `ready` says a write can be taken.
    this.ready = false;
    this.writes = null;
    this.engine = null;
    // Each scope the reading subscribed, by the engine's answer, and those whose answer has not come.
    this.subscriptions = new Map();
    this.subscribing = new Set();
    this.holds = new Map();
    this.listeners = new Set([() => this.emitStatus(), () => this.writes?.followInverses()]);
    this.statusHandlers = new Set();
    this.told = null;
    this.landingFailed = false;
    this.holdings = new Map();
    // What the server's read of the owner's progress said, as a reader's room opened, each subtree its roadmap's steps
    // own has come to, by step (§7): the device holds none of the owner's marks of them.
    this.subtrees = new Map();
    // Whether the server holds the roadmap as the room opens (`ReplicaRoadmap.served`).
    this.served = false;
    this.last = null;
    this.stopped = new AbortController();
    this.closed = false;
  }

  get status() { return this; }

  // The engine's replica says whose copies these are: nothing is asked of the network first.
  async settleHolder() {}

  // The roadmap as the device holds it once it can be shown, and null where it cannot be, which the room says with its
  // load error and the reading tells (`roadmap_load`): the engine could not open or did not stand within the bound, the
  // person may read no such roadmap here, or no answer came within the bound. A roadmap someone else owns shows its
  // owner's marks, the demo its staged ones, and how far each of its subtrees is, as the server reads them. The roadmap's
  // scope is the reading's to drop from the moment it asks for it, and the engine leaves a holder that left before its
  // subscription was taken closed, so a room that leaves while the engine takes the subscription leaves it unfollowed.
  async read({ signal }) {
    const answer = await this.open(signal);
    if (answer === null) return null;
    if (answer.unshown === 'missing') this.forgetLanding();
    if (answer.unshown) return this.unshown(answer.unshown);
    const { roadmap } = answer;
    performance.mark(OPENING_MARKS.whole);
    this.opened = roadmap;
    this.served = roadmap.served;
    this.openWrites(this.owns(roadmap));
    if (this.owns(roadmap)) return opened({ seed: roadmap.seed, overlay: roadmap.marks, workspace: roadmap.workspace, guides: roadmap.guides, filed: roadmap.filed });
    const { subtrees, ...overlay } = await this.ownerMarks(roadmap.seed);
    this.subtrees = subtrees;
    return opened({ seed: roadmap.seedOf(this.treeId, subtrees), overlay: this.demo ? stagedMarks() : overlay, workspace: null, guides: roadmap.guides });
  }

  // Whether the room reads the roadmap as its owner's: the person's own, in their list, but the demo, which every visitor
  // reads as a reader's.
  owns(roadmap) { return roadmap.mine && !this.demo; }

  // The owner's marks of a roadmap someone else owns, as the server reads them (`GET /v1/trees/{id}/progress`, §7), or the
  // steps' seeds where that read fails: the device holds none of them. The repository reports the failure, once a visit.
  async ownerMarks(seed) {
    try {
      return await this.repository.loadProgress(seed, { signal: AbortSignal.timeout(FIRST_COPY_MS) });
    } catch {
      return { completed: new Set(seed.nodes.filter((step) => step.status === 'complete').map((step) => step.id)), completedAt: {}, server: false,
        subtrees: new Map() };
    }
  }

  // What an address comes to for the person, for the tree picker, read from the copy as the room reads its roadmap (§7:
  // a device computes it from its copy): its name, how many steps it holds and whether it is theirs. The copy names no
  // author. Null where no roadmap they may read stands there; a copy that did not open, or no answer within the bound,
  // throws as a read the server never answered does (status 0).
  async readCard() {
    const answer = await this.open(this.stopped.signal);
    if (answer?.unshown === 'missing') return null;
    if (!answer?.roadmap) throw Object.assign(new Error('The roadmap at the address was not read'), { status: 0 });
    const { seed } = answer.roadmap;
    return { id: this.treeId, title: seed.title, author: null, steps: seed.nodes.length, mine: seed.mine };
  }

  // The reading's roadmap once the device can say what it is: `{ roadmap }` where it stands open, else `{ unshown }` saying
  // why it cannot be shown (`UNSHOWN`); null where the caller stopped waiting or the reading closed. The person's own open
  // roadmap waits, while the server answers, for every roadmap its counts read through; one the device has not read when
  // the server goes quiet or out of reach stands unread on its step. A reader's counts are the server's (`ownerMarks`).
  async open(signal) {
    const opened = await standingEngine(this.session, signal, this.timers);
    if (signal.aborted || this.closed) return null;
    if (!opened.engine) return { unshown: opened.unshown };
    this.engine = opened.engine;
    this.unwatch = this.engine.observeEngine(this.changed);
    const subscription = await this.subscribeTo(this.scope);
    if (signal.aborted || this.closed) return null;
    if (subscription === 'gone') return { unshown: 'missing' };
    const roadmap = await this.whenRead(signal, (read) => read.state !== 'waiting' && (read.state !== 'open' || !this.owns(read) || read.countsRead));
    if (signal.aborted) return null;
    if (roadmap.state === 'missing') return { unshown: 'missing' };
    if (roadmap.state !== 'open') return { unshown: 'unanswered' };
    return { roadmap };
  }

  // Why the room's roadmap cannot be shown (`UNSHOWN`), told as the reading gives up on it, once a visit.
  unshown(outcome) {
    if (!UNSHOWN.includes(outcome)) throw new TypeError('a roadmap is unshown for a reason UNSHOWN names');
    if (!this.toldRef.current) this.track('roadmap_load', { outcome });
    this.toldRef.current = true;
    return null;
  }

  // Each change the replica draws after the room opened, handed on in the room's shapes; what the device tells of the
  // person's own changes as it opens and after each change; the server's tail of the roadmap's activity once it answers,
  // where the server held the roadmap as the room opened.
  follow({ onTree, onProgress, onWorkspace, onGuides, onFiled, onLanding, onActivity }) {
    if (this.ready && this.room) this.room.sessionRef.current = this.writes;
    let shown = this.opened;
    let own = this.ready;
    onLanding(this.landing());
    this.listeners.add(() => {
      const roadmap = this.roadmap();
      if (own && (roadmap.state === 'missing' || !roadmap.mine)) this.forgetLanding();
      own = own && roadmap.state !== 'missing' && roadmap.mine;
      if (roadmap === shown || roadmap.state !== 'open') return;
      shown = roadmap;
      onTree(roadmap.seedOf(this.treeId, this.subtrees));
      if (this.owns(roadmap)) {
        onProgress(roadmap.marks);
        onWorkspace(roadmap.workspace);
        onLanding(this.landing());
      }
      onGuides(roadmap.guides);
      if (own) onFiled(roadmap.filed);
    });
    if (this.served) this.repository.loadActivity({ limit: 200, signal: this.stopped.signal })
      .then((events) => { if (!this.closed && events.length) onActivity(events); });
  }

  // §6 What the device tells its owner once of their own changes on this roadmap, from the domain's `landingOf`: a line a
  // step, in the room's names; nothing on a roadmap someone else owns. `cameBack` where the person's change brought the
  // step back; `follows` with the names of the deleted steps it was linked from and of the steps it follows through them
  // (null where the device holds none). `told` is what saying the line clears from the device's note. A read that fails
  // tells nothing and reports once, and the room reads on.
  landing() {
    if (!this.ready) return [];
    try {
      const { follows, cameBack, note } = this.writes.runner.read(this.scope, (read) => landingOf(this.treeId, read));
      return [
        ...follows.map(({ node, incoming, removed, followed }) => ({
          key: `follows:${node}:${incoming.map(([from]) => from).join('\n')}`, step: node, rule: 'follows',
          removed: removed.map(({ name }) => name), followed: followed.map(({ name }) => name),
          told: { nodes: note.nodes.includes(node) ? [node] : [], edges: incoming },
        })),
        ...cameBack.map((step) => ({ key: `cameBack:${step}`, step, rule: 'cameBack', told: { revived: [step] } })),
      ];
    } catch (error) {
      if (!this.landingFailed) this.report('roadmap-replica-landing', error);
      this.landingFailed = true;
      return [];
    }
  }

  // The person was shown these lines: the device clears what they said from its note, out of the Undo stack.
  tell(lines) {
    const told = (part) => lines.flatMap((line) => line.told[part] ?? []);
    return this.writes.settle([new ClearLanding(this.treeId, { nodes: told('nodes'), edges: told('edges'), revived: told('revived') })], 'landing');
  }

  // The reading found its roadmap gone, or the person's own roadmap left their list: where the domain reads it gone from
  // the list, the device's note of it goes whole, so a roadmap that never opens again keeps no name of its steps here.
  forgetLanding() {
    if (!this.writes) this.openWrites(false);
    this.writes.settle([new ClearLanding(this.treeId, {})], 'landing');
  }

  // The person's roadmaps whole, for a reading that takes every one of them (Settings' export; a reading of no roadmap):
  // once the device can say what each is, from the whole copy it holds or the server's. Null where the engine did not
  // stand within the bound.
  async readEveryRoadmap({ signal }) {
    this.engine = (await standingEngine(this.session, signal, this.timers)).engine ?? null;
    if (!this.engine || signal.aborted) return null;
    this.unwatch = this.engine.observeEngine(this.changed);
    return this.whenRead(signal, (roadmaps) => roadmaps.everyRoadmapRead);
  }

  // The person's roadmaps as the switcher lists them, for a door or a surface that lists them or goes to the newest (Your
  // roadmaps, `#/app`, Home's row; a reading of no roadmap): once the device can say what each is, as
  // `readEveryRoadmap` waits, and again after each change, the account's or, signed out, the browser's own, with the write
  // door open. Where the copy does not stand within the bound the list is unread (`onUnread`, with why, as `UNSHOWN` names
  // it), and the reading lists it once the copy stands, however late; a copy that could not open leaves it unread. As it
  // lists them it settles the folders two devices made under one name, silently (`ReplicaFolders.settleTwins`).
  // `onOffers` hears that the acts still offered an Undo may have changed, from the moment the copy stands.
  async followRoadmaps({ signal, onList, onUnread, onOffers = () => {} }) {
    const first = await standingEngine(this.session, signal, this.timers);
    if (signal.aborted || this.closed) return;
    if (!first.engine) onUnread(first.unshown);
    const { engine } = first.unshown === 'unopened' ? await standingEngine(this.session, signal, this.timers, null) : first;
    if (!engine || signal.aborted || this.closed) return;
    this.engine = engine;
    this.unwatch = engine.observeEngine(this.changed);
    this.openWrites(false);
    this.listeners.add(onOffers);
    onOffers();
    await this.whenRead(signal, (roadmaps) => roadmaps.everyRoadmapRead);
    if (signal.aborted || this.closed) return;
    const show = () => {
      this.writes.folders.settleTwins();
      onList(this.list());
    };
    this.listeners.add(show);
    show();
  }

  // The account's roadmaps as the switcher lists them, where the replica keeps them; null before the engine stands, when
  // the device cannot say which roadmaps are the person's.
  list() {
    return this.engine ? this.roadmap().list(this.place) : null;
  }

  // The same roadmaps in their folders, and those in none (`ReplicaRoadmap.groupedList`); null as `list` is.
  groupedList() {
    return this.engine ? this.roadmap().groupedList(this.place) : null;
  }

  // Where the replica's roadmaps live: the account it is bound to, or this device.
  get place() { return this.engine.getSnapshot().state === 'bound' ? 'account' : 'device'; }

  // The one thing to do next on the person's roadmaps, as Home's row says it; unread before the engine stands, as the list is.
  nextUp() {
    return this.engine ? this.roadmap().nextUp() : { kind: 'unread' };
  }

  // The person's roadmaps a step of `from` may open, as the tree picker lists them, and what the death of roadmaps
  // takes from their others, as a delete's question counts it; null before the engine stands, as the list is.
  openable(from) {
    return this.engine ? this.roadmap().openable(from) : null;
  }

  openersOf(...ids) {
    return this.engine ? this.roadmap().openersOf(...ids) : null;
  }

  // How many roadmaps stand under one of the person's, at any depth, as a folder's delete counts them.
  subtreesUnder(id) { return this.engine ? this.roadmap().subtreesUnder(id) : 0; }

  // The other folder of the person's that holds a name, for the folder `own` or for a new one (null), as the domain compares
  // names (`Folders.takenBy`): `{ id, name }`, null where the name is free to it.
  folderHolding(name, own) {
    const folder = this.engine ? this.roadmap().account.folders.takenBy(name, own) : null;
    return folder && { id: folder.id, name: folder.name };
  }

  // The ids of the acts on the person's list the engine still holds, so an Undo takes each back; null before the engine
  // stands.
  undoOffers() {
    return this.engine ? new Set(this.observe(RoadmapScopes.account).undoOffers.map(({ id }) => id)) : null;
  }

  // An address of one of the person's roadmaps, a root or a subtree, as the tree picker reads one and a way back names it:
  // null where the replica keeps no such roadmap of theirs.
  card(id) {
    return this.engine ? this.roadmap().card(id) : null;
  }

  // The write door: the kit's runner over the engine, and the room's session over it, which takes the room's writes on
  // the open roadmap where it is the person's own (`mine`) and their roadmaps' names from any room.
  openWrites(mine) {
    const runner = new ActionRunner(new EngineReplica(this.engine), registry, DEVICE_ZONE);
    this.writes = new ReplicaSession({ treeId: this.treeId, runner, roadmap: () => this.roadmap(), say: this.say,
      settles: () => this.engine.getSnapshot().state === 'bound', onStatus: () => this.emitStatus() });
    this.ready = mine;
  }

  close() {
    if (this.closed) return;
    this.closed = true;
    this.ready = false;
    this.writes?.close();
    this.stopped.abort();
    this.unwatch?.();
    for (const { hold, stop } of this.holds.values()) {
      stop();
      hold.release();
    }
    this.listeners.clear();
    this.statusHandlers.clear();
    for (const scope of this.subscriptions.keys()) this.engine.unsubscribe(scope).catch(() => {});
  }

  // The roadmaps once `read` says the device can say what they are: from the copy it holds, or the server's answers. Where
  // the engine cannot reach the server, once nothing is left to read from the device (every subscription taken, every
  // scope's stored rows loaded), it says what it holds; once the bound passes with no answer, nothing the device holds
  // having changed since the last, it stops waiting.
  whenRead(signal, read) {
    return new Promise((resolve) => {
      let roadmap = null;
      let timer = null;
      const check = () => {
        const before = roadmap;
        roadmap = this.roadmap();
        const { connection, authPaused, upgradeRequired } = this.engine.getSnapshot();
        const cut = connection !== 'online' || authPaused || upgradeRequired;
        const nothingLeft = this.subscribing.size === 0 && [...this.holds.values()].every(({ hold }) => hold.getSnapshot().loaded);
        if (read(roadmap) || (cut && nothingLeft)) return finish();
        if (roadmap === before) return;
        this.timers.clearTimeout(timer);
        timer = this.timers.setTimeout(finish, FIRST_COPY_MS);
      };
      const finish = () => {
        this.listeners.delete(check);
        this.timers.clearTimeout(timer);
        signal.removeEventListener('abort', finish);
        resolve(roadmap);
      };
      signal.addEventListener('abort', finish, { once: true });
      this.listeners.add(check);
      check();
    });
  }

  // Every hold, and the engine's own state, says a publication happened: the readings run once it has reached every
  // hold.
  changed = () => {
    if (this.scheduled || this.closed) return;
    this.scheduled = true;
    queueMicrotask(() => {
      this.scheduled = false;
      if (!this.closed) for (const listener of [...this.listeners]) listener();
    });
  };

  // The roadmap as the replica holds it now, observing every scope it is read through: the account's list, every roadmap
  // of the account and, for a roadmap not in it, that roadmap and each roadmap above it, so the person's own roadmaps are
  // listed whatever room is open. Unchanged records answer the reading they answered before.
  roadmap() {
    const list = this.observe(RoadmapScopes.account);
    const listed = new Map(list.drawn.filter((record) => record.t === Roadmap.type).map((record) => [String(record.id), record]));
    const folders = list.drawn.filter((record) => record.t === Folder.type);
    const ids = this.treeId === null || listed.has(this.treeId) ? [...listed.keys()] : [...new Set([...this.lineage(), ...listed.keys()])];
    const rows = this.engine.readDeviceRows('roadmap');
    const held = ids.map((id) => this.holding(id, listed.get(id) ?? null, Object.hasOwn(rows, RoadmapScopes.made(id))));
    const listRead = list.firstPullComplete && list.loaded;
    const same = (before, now) => before.length === now.length && before.every((item, index) => item === now[index]);
    if (this.last && this.last.listRead === listRead && same(this.last.held, held) && same(this.last.folders, folders)) return this.last.roadmap;
    this.last = { listRead, held, folders, roadmap: new ReplicaRoadmap(registry, this.treeId, held, { listRead, folders }) };
    return this.last.roadmap;
  }

  // The open roadmap and each roadmap above it, as their metas name them, each subscribed as the room comes to read it.
  lineage() {
    const ids = [];
    for (let id = this.treeId; id !== null && !ids.includes(id);) {
      ids.push(id);
      const scope = RoadmapScopes.tree(id);
      this.subscribeTo(scope);
      const meta = this.observe(scope).drawn.find((record) => record.t === RoadmapMeta.type);
      id = meta ? RoadmapMeta.decode(Fields.record(meta)).parent?.tree ?? null : null;
    }
    return ids;
  }

  // The engine's answer to the reading's one subscription of a scope it comes to read, taken while the reading is open,
  // so the server's copy of it arrives; the reading lets each go once, as it closes. Until the engine has taken the
  // subscription the scope is not read: the engine reads a scope it does not pull as pulled and holding nothing, so a
  // roadmap above the open one would read as empty, and the open one as hidden.
  subscribeTo(scope) {
    if (this.closed) return null;
    if (!this.subscriptions.has(scope)) {
      const answer = this.engine.subscribe(scope);
      this.subscriptions.set(scope, answer);
      this.subscribing.add(scope);
      answer.catch(() => {}).finally(() => {
        this.subscribing.delete(scope);
        this.changed();
      });
    }
    return this.subscriptions.get(scope);
  }

  // What the replica holds of one roadmap, its tree scope subscribed, the same holding while the engine publishes the very
  // same lists: an observation keeps a list it left alone, so a publication costs what changed, not the roadmap's size. It
  // holds the server's whole copy once the first pull of its tree scope has ended and, for one of the person's own, of
  // their overlay of it too, where the owner's marks are. The engine pulls the person's own roadmaps for their list; any
  // other it pulls only once it has taken the reading's subscription, and reads as pulled and empty before. `made` says
  // the device holds its row saying it made the roadmap.
  holding(id, record, made) {
    this.subscribeTo(RoadmapScopes.tree(id));
    const tree = this.observe(RoadmapScopes.tree(id));
    const overlay = this.observe(RoadmapScopes.overlay(id));
    const whole = (scope) => scope.firstPullComplete && scope.loaded;
    const read = record === null ? !this.subscribing.has(RoadmapScopes.tree(id)) && whole(tree) : whole(tree) && whole(overlay);
    const known = this.holdings.get(id);
    if (known && known.record === record && known.read === read && known.made === made && known.records === tree.drawn
      && known.stored === tree.stored && known.overlay === overlay.drawn && known.queued === overlay.pending) return known;
    const held = new HeldRoadmap({ id, record, tree: tree.drawn, stored: tree.stored, overlay: overlay.drawn, queued: overlay.pending, read, made });
    this.holdings.set(id, held);
    return held;
  }

  // The scope's snapshot, through the one hold this reading keeps on it until it closes.
  observe(scope) {
    if (!this.holds.has(scope)) {
      const hold = this.engine.observe(scope);
      this.holds.set(scope, { hold, stop: hold.subscribe(this.changed) });
    }
    return this.holds.get(scope).hold.getSnapshot();
  }

  subscribeStatus(handler) {
    this.statusHandlers.add(handler);
    handler(this.statusSnapshot());
    return () => this.statusHandlers.delete(handler);
  }

  // What the room's status line reads, in the words of roadmap's own session: whether the browser reports a network and
  // whether the engine may reach the server, and the roadmap's changes the server has not taken, waiting or on their
  // way, its own and those a command predicts into it. What cannot land waits in its one place (§6), not here.
  statusSnapshot() {
    const state = this.engine?.getSnapshot() ?? null;
    const outbox = (scope) => this.holds.get(scope)?.hold.getSnapshot().outbox ?? { ready: 0, sent: 0 };
    const tree = outbox(this.scope), overlay = outbox(RoadmapScopes.overlay(this.treeId));
    const snapshot = {
      phase: state?.connection === 'online' && !state.authPaused && !state.upgradeRequired ? 'live' : 'connecting',
      online: state === null ? this.session.getSnapshot().online : state.connection !== 'offline',
      structurePending: tree.ready, progressPending: overlay.ready, structureInFlight: tree.sent, progressInFlight: overlay.sent,
      receiptVersion: this.writes?.receiptVersion ?? 0,
    };
    if (this.told && Object.keys(snapshot).every((key) => this.told[key] === snapshot[key])) return this.told;
    this.told = Object.freeze(snapshot);
    return this.told;
  }

  emitStatus() {
    const previous = this.told;
    const snapshot = this.statusSnapshot();
    if (snapshot === previous) return;
    for (const handler of this.statusHandlers) handler(snapshot);
  }
}
