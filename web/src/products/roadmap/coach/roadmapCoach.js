// The browser's Roadmap Coach (Roadmap Coach §8): one per page, bound to no screen. It admits a question, asks the person
// to turn Coach on where it is not (`aiServices`, platform/ai-services), opens its records and runs the turn on the Coach
// engine's `TurnRunner` with roadmap's host and profile, each model round a call to the AI service; it recovers or ends
// what a closed tab left running, ends what a sign-out cuts off, and keeps each direct write's Undo while the room holds
// it. A screen reads its snapshot and the person's records; `coach/README.md` says how.

import { lengthIn } from '../../../../../packages/api-contract/sync/reference/core/values.js';
import { refusalOf, Witnessed } from '../../../platform/agent/access.js';
import { preparePicture } from '../../../platform/agent/pictures.js';
import { browserRuntime } from '../../../platform/agent/runtime.js';
import { HostRefused, HostUnavailable, TurnRunner } from '../../../platform/agent/turn.js';
import { AiClient } from '../../../platform/ai/client.js';
import { installationOf } from '../../../platform/ai/installation.js';
import { HttpAiTransport } from '../../../platform/ai/wire.js';
import { aiServicesOf } from '../../../platform/ai-services/aiServices.js';
import { ActDecision } from '../../../platform/domain-kit/acts.js';
import { Id } from '../../../platform/domain-kit/entities.js';
import { TextSpec, precondition } from '../../../platform/domain-kit/values.js';
import { API_BASE } from '../../../shell/apiBase.js';
import { SettleApplying } from '../domain/apply.js';
import { CoachMessage, CoachPictureRow, CoachThread, CoachTurnBounds, EndTurn, OpenTurn, SweepPictures } from '../domain/conversation.js';
import { RoadmapLimits, RoadmapScopes } from '../domain/roadmapRules.js';
import { DeleteConversation, ForgetRunningTurn, InterruptStaleTurn, RecordWriteFate, RecoverMark, coachRowsAtSignOut, threadAnswering, writersOwn }
  from '../domain/turnRecords.js';
import { reportRoadmapFailure } from '../reportFailure.js';
import { DEVICE_ZONE, ReplicaReading } from '../room/ReplicaReading.js';
import { RoadmapProfile } from './profile.js';
import { NO_STANDING, roomStanding } from './roomStanding.js';
import { RoadmapToolHost } from './toolHost.js';
import { RoadmapTurn, RoadmapTurnHost, SeatRecords } from './turnHost.js';
import { RoadmapTurnTelemetry } from './turnTelemetry.js';

// The lock a browser opens and recovers its turns under, across its tabs.
const OPENING = 'roadmap.coach.opening';
// The refusals that stand until the seat's own state changes: Coach switched off, an update, a sign-in.
const SEAT_REFUSALS = new Set(['off', 'update', 'sign-in']);
const EMPTY = Object.freeze({ draft: '', turn: null, stopping: false, calling: null, refusal: null, fault: null, withdrawn: null, allowance: null, live: null,
  writes: Object.freeze([]) });

// A file the browser cannot read as a picture, or cannot fit within a copy's bounds: the person's to choose again, no fault.
export class PictureRefused extends Error {
  constructor() { super('picture refused'); this.name = 'PictureRefused'; }
}

// A picture chosen for a question, as `send` takes it: the original and the copy the model reads, each within gym's
// bounds (§8). A file that is no picture the browser reads throws `PictureRefused`.
export function prepareCoachPicture(file) {
  return preparePicture(file, {
    original: { edge: CoachTurnBounds.pictureEdge, bytes: CoachTurnBounds.pictureBytes },
    model: { edge: CoachTurnBounds.modelPictureEdge, bytes: CoachTurnBounds.modelPictureBytes },
    refused: () => new PictureRefused(),
  });
}

// The open, refused as busy while a turn this browser still writes answers in the conversation: a conversation is
// answered by one turn at a time across a browser's tabs.
function openAlone(open) {
  return {
    refusals: open.refusals,
    load: (read) => ({ open: open.load(read), busy: open.thread !== null && read.inScope(RoadmapScopes.account, (account) => threadAnswering(account, open.thread)) }),
    decide: (loaded, ids) => (loaded.busy ? ActDecision.refuse({ kind: 'busy' }) : open.decide(loaded.open, ids)),
  };
}

export class RoadmapCoach {
  constructor({ engine, ai, aiServices, telemetry, runtime = browserRuntime(), profile = new RoadmapProfile(), zone = DEVICE_ZONE,
    online = () => globalThis.navigator?.onLine !== false, now = () => performance.now(), textEvery = 1000, timers = globalThis, track }) {
    this.engine = engine;
    this.aiServices = aiServices;
    this.runtime = runtime;
    this.profile = profile;
    this.timers = timers;
    this.online = online;
    this.track = track;
    this.tells = telemetry;
    this.host = new RoadmapTurnHost({ engine, catalog: profile.catalog, profile, telemetry, zone, newPictureId: () => runtime.newId(), now, timers, textEvery });
    this.ai = new Witnessed(ai);
    this.runner = new TurnRunner({ host: this.host, ai: this.ai, telemetry, runtime });
    this.room = null;
    this.everyRoadmap = null;
    // The turn the seat this page draws runs here; a seat that left takes its turn with it.
    this.running = null;
    // The end of the turn a seat that left was running, which the seat that came waits for before it runs one of its own.
    this.leaving = Promise.resolve();
    this.started = false;
    this.sweep = null;
    this.listeners = new Set();
    this.called = null;
    this.seatHeld = this.binding;
    this.snapshot = Object.freeze({ ...EMPTY, seat: this.seatHeld });
    this.host.subscribe(() => this.publish({ live: this.host.live }));
    this.host.wrote = (write) => this.publish({ writes: Object.freeze([...this.snapshot.writes, write]) });
    this.host.calling = (call) => {
      this.called = call;
      this.publish({ calling: call.name });
    };
    engine.observeEngine?.(() => { if (this.binding !== this.seatHeld) this.leaveSeat(); });
  }

  // The seat the page draws: the engine's binding, which a sign-in in place changes and a re-identify keeps; and as the
  // engine's turn names it, an account's (`bound`) or the browser's own signed out (`anon`).
  get binding() { return this.engine.activeBinding(); }
  get seat() { return { kind: this.engine.device.activeReplica.meta.state === 'bound' ? 'bound' : 'anon', key: this.binding }; }

  // The person's records under the seat the page draws now: what a screen reads a conversation and History through, and
  // what a proposal's Apply, Reject, review and Undo run their acts on.
  records() { return this.host.records(this.binding); }

  // A read of the person's records as the device draws them now; null while the seat changes under the page.
  drawn(body) {
    try { return this.records().read(RoadmapScopes.account, body); }
    catch (error) {
      if (error instanceof HostUnavailable) return null;
      throw error;
    }
  }

  listen = (listener) => { this.listeners.add(listener); return () => this.listeners.delete(listener); };
  getSnapshot = () => this.snapshot;

  publish(patch) {
    this.snapshot = Object.freeze({ ...this.snapshot, ...patch });
    for (const listener of this.listeners) listener();
  }

  // The field's words, in the snapshot alone: nothing of an unsent question is written to the browser's storage, and the
  // seat that leaves takes them with it.
  setDraft(text) { this.publish({ draft: text }); }

  // The room open on a roadmap hands itself over, and takes itself back as it leaves or changes: `{ treeId, owner,
  // reading, session, held, marks, activity }`, the roadmap it shows, whether the person may write it there, its reading
  // of the device's copy, and, each read as a call needs it, its session, the steps under its Board's held delete and the
  // marks it shows a reader; and its Activity. A turn about one roadmap reads the room open on it at each call, and runs
  // only while one is. A room that hands itself over again in the same task, one of its values having changed, never
  // left: what its leaving means is read once that task has ended.
  enterRoom(room) {
    this.room = room;
    return () => {
      if (this.room !== room) return;
      this.room = null;
      queueMicrotask(() => this.roomLeft());
    };
  }

  // The room open on `treeId` now, null where none is.
  roomOn(treeId) { return treeId !== null && this.room?.treeId === treeId ? this.room : null; }

  // A room took itself back: the Undo of a write whose session closed with it is offered no more, and a turn about a
  // roadmap no room is open on any longer is stopped, keeping its words so far.
  roomLeft() {
    const held = this.snapshot.writes.filter((write) => !write.receipt.session.closed);
    if (held.length !== this.snapshot.writes.length) this.publish({ writes: Object.freeze(held) });
    const live = this.running;
    if (!live || live.lease.about === null || live.lease.tools === null || this.roomOn(live.lease.about) !== null) return;
    live.roomLeft = true;
    this.runner.stop();
    this.publish({ stopping: true });
  }

  // The account in this page changed under Coach: a sign-out or a sign-in in this tab or another, or a session that ended
  // elsewhere. Nothing of the seat that left stays in the page: its pass, its allowance, its refusal, the field's words,
  // a question taken back with its picture, the Undo of its writes. A turn still running here ends with the seat, and a
  // screen starts Coach afresh for the seat that came.
  leaveSeat() {
    this.seatHeld = this.binding;
    this.ai.clearPass();
    this.leaving = this.runner.seatWillChange().catch((error) => this.storageFault(error));
    this.running = null;
    this.everyRoadmap?.reading.close();
    this.everyRoadmap = null;
    this.started = false;
    if (this.sweep !== null) this.timers.clearInterval(this.sweep);
    this.sweep = null;
    this.snapshot = Object.freeze({ ...EMPTY, seat: this.seatHeld });
    for (const listener of this.listeners) listener();
  }

  // As the room mounts on a seat (§7, W-19): a row found `applying` names an Apply that landed in a tab that closed or
  // crashed, and its proposal is settled applied.
  settleApplying() {
    return this.records().act(new SettleApplying())
      .catch((error) => { if (!(error instanceof HostUnavailable)) reportRoadmapFailure('roadmap-coach-apply', error); });
  }

  // The mark this page's Coach is writing now, the input of its running `set_progress` call (`{ treeId, nodeId, status }`),
  // else null: its receipt's band says that mark, so the room says nothing of it as it arrives.
  marking() { return this.snapshot.calling === 'set_progress' ? this.called.input : null; }

  // When Coach first opens on this page, once a seat: each turn a closed tab left is read back or ended, the pictures no
  // message names go, the allowance says whether a question could be asked, and each minute the turns a tab has left
  // since and a turn nobody ends are settled.
  start() {
    if (this.started) return;
    this.started = true;
    this.settleLeft().catch((error) => this.storageFault(error));
    this.readAllowance();
    const sweep = () => this.endStale().catch((error) => this.storageFault(error));
    sweep();
    this.sweep = this.timers.setInterval(sweep, 60_000);
    this.sweep?.unref?.();
  }

  // The minute's sweep (Coach engine §5). The process ends: a turn this browser marks whose tab has closed since is read
  // back or ended, asking the browser's opening lock without waiting. A turn nobody ends: a running Coach message no
  // write has reached for thirty minutes, by the server's clock as the live sync connection measures it, ends
  // `interrupted`; a device whose sync is not live ends none.
  async endStale() {
    await this.settleLeft({ wait: false });
    const { syncLive, serverNow } = this.engine.freshness(RoadmapScopes.account);
    if (!syncLive || !Number.isFinite(serverNow)) return;
    const records = this.records();
    const running = records.read(RoadmapScopes.account, (read) => read.repository(CoachMessage).all('drawn')
      .filter((message) => message.isCoach && message.state === 'running').map((message) => message.id));
    for (const id of running) {
      if (this.running?.lease.turn.coach.equals(id)) continue;
      await records.act(new InterruptStaleTurn(id, serverNow));
    }
  }

  // Coach engine §7: before a question is sent, the allowance says whether one could be asked. What it says replaces the
  // seat's own standing refusal, or none; a refusal that answered one question stays as it was shown until the next.
  async readAllowance() {
    const seat = this.seatHeld;
    const allowance = await this.ai.allowance({ use: RoadmapProfile.name, version: RoadmapProfile.version });
    if (allowance?.failure || seat !== this.seatHeld) return;
    const shown = this.snapshot.refusal;
    if (shown !== null && !SEAT_REFUSALS.has(shown.state)) return this.publish({ allowance });
    return this.publish({ allowance, refusal: allowance.code === 'ok' ? null : refusalOf({ code: allowance.code, allowance }) });
  }

  // What still stands between the person and a question once a new one is asked or a turn answers: the seat's own state
  // (Coach switched off, an update, a sign-in), until the allowance reads open again, which the next question asks. A
  // refusal that answered one question (busy, offline, too long, no answer) or a cap stands no longer.
  standing() { return SEAT_REFUSALS.has(this.snapshot.refusal?.state) ? this.snapshot.refusal : null; }

  // Coach engine §5, the process ends: each turn the device marks is settled, one at a time. A mark naming a message its
  // writer ended lets go of it, and so does one naming a message gone from a replica caught up with its log; a turn this
  // replica has not ended is read back where its last round's answer can still be read, and ended `interrupted`
  // otherwise, as the engine decides. One whose lock another tab holds is that tab's for as long as it holds it: `tried`
  // names the turns this pass asked for, and no pass remembers them for the next. With none left to read back, the
  // pictures no message names any more leave a device caught up with its log. `wait` false asks the opening lock without
  // waiting.
  async settleLeft({ wait = true, tried = new Set() } = {}) {
    return this.runtime.withLock(OPENING, { ifAvailable: !wait }, async (acquired) => {
      if (!acquired || this.running) return;
      const binding = this.binding;
      const records = this.host.records(binding);
      const marked = await records.act(new RecoverMark());
      for (const row of marked.result) {
        const id = new Id(row.message, CoachMessage);
        const named = records.read(RoadmapScopes.account, (read) => {
          const message = read.repository(CoachMessage).find(id, 'drawn');
          return { message, own: message !== null && writersOwn(message, read.replica, true), caughtUp: read.caughtUpWithItsLog() };
        });
        if (named.message === null ? named.caughtUp : !named.own) await records.act(new ForgetRunningTurn(id));
        if (!named.own || tried.has(row.message)) continue;
        tried.add(row.message);
        // A turn whose own lock a tab holds is being answered there: this page neither takes it up nor shows it as its own.
        if (!await this.runtime.withLock(row.message, { ifAvailable: true }, (free) => free)) continue;
        const lease = new RoadmapTurn({ turn: { thread: named.message.threadId, person: id, coach: id }, binding });
        this.launch({ lease, question: '', picture: null, tried }, true);
        await lease.held;
        return;
      }
      const swept = await records.act(new SweepPictures());
      if (swept.kind === 'refused') this.tells.fault('sweep', new Error('the picture sweep was refused'));
    });
  }

  // A question asked (§8), in order: the turn it opened, or null with the reason in the snapshot and the question kept
  // in the field. `thread` continues a conversation; `about` starts one, `{ treeId, stepId }`, `treeId` null for all of
  // the person's roadmaps. A picture is `{ original, model }` as `prepareCoachPicture` gives it. The question is the
  // seat's it was asked under: where that seat has left by the time the browser's opening lock comes, nothing is opened,
  // kept or sent, and the seat that came is told nothing of it. A standing refusal of the seat's own heals here: the
  // allowance is read again first, and the question goes on where it now reads open. Where Coach is not on the person is
  // asked once nothing else refuses the question, and nothing is kept or sent, the installation a signed-out seat asks with
  // included, unless they turn it on; a question put off returns null with no reason and stays in the field.
  async send({ question, picture = null, thread = null, about = null }) {
    precondition((thread === null) !== (about === null), 'a question names its conversation, or what a new one is about');
    const binding = this.binding;
    if (this.standing() !== null) await this.readAllowance();
    if (this.binding !== binding) return this.seatLeft();
    this.publish({ refusal: this.standing(), fault: null, withdrawn: null });
    if (this.running) return this.refusing({ state: 'busy' });
    if (this.snapshot.refusal) return this.refusing(this.snapshot.refusal);
    if (lengthIn('bytes', question) > RoadmapLimits.questionBytes) return this.refusing({ state: 'too-long' });
    if (!this.online()) return this.refusing({ state: 'offline' });

    if (!await this.aiServices.ask('send-to-coach')) return null;
    if (this.binding !== binding) return this.seatLeft();

    let scope;
    let everyRoadmap = null;
    try {
      scope = thread === null ? about : this.host.records(binding).read(RoadmapScopes.account, (read) => {
        const found = read.repository(CoachThread).find(thread, 'drawn');
        return found && { treeId: found.treeId, stepId: found.stepId };
      });
      if (scope === null) return this.faulted('gone');
      if (scope.treeId !== null && this.roomOn(scope.treeId) === null) return this.faulted('no-room');
      // A roadmap still arriving is waited for here, never under the browser's one opening lock.
      if (scope.treeId === null) everyRoadmap = await this.readingOfEveryRoadmap(binding);
    } catch (error) {
      if (error instanceof HostUnavailable) return this.seatLeft();
      throw error;
    }
    return this.runtime.withLock(OPENING, { ifAvailable: false }, () => this.open({ question, picture, thread, scope, binding, everyRoadmap }));
  }

  // A browser opens its turns one at a time: the open's write and the engine taking the turn's own lock happen under one
  // lock, so another tab's recovery never meets a fresh turn before its lock is held. The turn reads the room at each
  // call: the room open on its roadmap now, for its reading, its session, its held steps and a reader's marks, and for a
  // conversation about all roadmaps the held steps of whatever room is open beneath it.
  async open({ question, picture, thread, scope, binding, everyRoadmap }) {
    if (this.binding !== binding) return this.seatLeft();
    if (this.running) return this.refusing({ state: 'busy' });
    if (scope.treeId !== null && this.roomOn(scope.treeId) === null) return this.faulted('no-room');
    const records = this.host.records(binding);
    let lease;
    try {
      const row = picture && CoachPictureRow.of(this.runtime.newId(), picture.original, picture.model);
      const opened = await records.act(openAlone(new OpenTurn({ thread, about: thread === null ? { treeId: scope.treeId, stepId: scope.stepId ?? null } : null,
        question, pictures: row ? [row.picture] : [], kept: row ? { [row.id]: row.json } : {} })));
      if (opened.kind === 'refused') {
        if (opened.refusal.kind === 'busy') return this.refusing({ state: 'busy' });
        return this.faulted(opened.refusal.kind === 'gone' ? 'gone' : 'unsaved');
      }
      const turn = { thread: new Id(opened.result.thread, CoachThread), person: new Id(opened.result.person, CoachMessage),
        coach: new Id(opened.result.coach, CoachMessage) };
      const room = () => this.roomOn(scope.treeId);
      const tools = new RoadmapToolHost({ about: scope.treeId, catalog: this.profile.catalog, session: () => room()?.session() ?? null,
        activity: (row, options) => room()?.activity(row, options),
        standing: () => {
          const beneath = scope.treeId === null ? this.room : room();
          if (scope.treeId !== null && beneath === null) return NO_STANDING;
          return roomStanding(scope.treeId === null ? everyRoadmap : beneath.reading,
            { ...(beneath ? { held: beneath.held(), heldIn: beneath.treeId } : {}), ...(scope.treeId === null ? {} : { marks: beneath.marks() }) });
        },
        mintProposalIds: (type) => records.mintId(type), records: { mint: (minted) => this.host.mint(binding, minted) }, ...(this.track ? { track: this.track } : {}) });
      lease = new RoadmapTurn({ turn, about: scope.treeId, step: scope.stepId ?? null, writes: room()?.owner === true, binding, room, tools });
    } catch (error) {
      if (error instanceof HostUnavailable) return this.seatLeft();
      this.tells.fault('storage', error);
      return this.faulted('unsaved');
    }
    this.setDraft('');
    this.launch({ lease, question, picture }, false);
    await lease.held;
    return lease.turn;
  }

  // The seat a question was asked under has left: it is told as refused, and nothing of it is shown to the seat that came.
  seatLeft() {
    this.tells.askRefused('account-changing');
    return null;
  }

  // The device's copy of every roadmap of the person's, for a conversation about all of them, read once a seat and
  // followed while the seat stands: it waits, within the room's own bound, for each roadmap the device is still bringing.
  async readingOfEveryRoadmap(binding) {
    if (this.everyRoadmap?.binding !== binding) {
      const engine = this.engine;
      const snapshot = { engine, ready: true, error: false, online: true, signedIn: engine.device.activeReplica.meta.state === 'bound' };
      const reading = new ReplicaReading({ treeId: null, timers: this.timers, session: { getSnapshot: () => snapshot, subscribe: () => () => {} } });
      this.everyRoadmap = { binding, reading, read: reading.readEveryRoadmap({ signal: new AbortController().signal }) };
    }
    const { reading, read } = this.everyRoadmap;
    await read;
    return reading;
  }

  launch(live, recover) {
    this.running = live;
    this.host.prepare(live.lease);
    this.publish({ turn: live.lease.turn, stopping: false, calling: null });
    const { lease } = live;
    const input = { turnId: lease.turnId, seat: this.seat, question: TextSpec.isBlank(live.question) ? '' : live.question };
    // The fates of this turn's receipts asked for while it still answers, written once its end has put them on its message.
    live.fates = [];
    const run = this.leaving.then(() => {
      const running = this.runner.run(input, this.profile.of({ seat: input.seat.kind, about: lease.about, writes: lease.writes }), { recover });
      // A room that left before the engine took the turn stops it as it starts.
      if (live.roomLeft) this.runner.stop();
      return running;
    });
    // A run that ends before the engine took the lease lets the open's lock go all the same.
    run.then(lease.hold, lease.hold);
    live.done = run
      .then((end) => this.settled(end, live), (error) => this.broke(error, live))
      .catch((error) => this.tells.fault('settle', error))
      .finally(() => {
        // A turn whose seat left settles nothing here: the page is the seat's that came.
        if (this.running !== live) return;
        this.running = null;
        this.publish({ turn: null, stopping: false, calling: null });
        // The next turn a closed tab left is read back once this one is settled.
        if (recover) this.settleLeft({ tried: live.tried }).catch((error) => this.storageFault(error));
      });
  }

  // How the engine's run came back, as a screen will say it: a turn withdrawn returns to the field with what refused it; a
  // failed end says what failed it. A run that wrote no end is the seat change's, or the record's that went, to settle.
  async settled(end, live) {
    if (this.running !== live) return;
    const failure = this.ai.failure;
    this.ai.failure = null;
    if (end === null) return;
    const { lease } = live;
    for (const receipt of live.fates) await this.recordFate(this.host.records(lease.binding), lease.turn.coach, receipt);
    if (lease.withdrawn) {
      const refusal = failure ? refusalOf(failure) : { state: 'offline' };
      this.tells.askRefused(refusal.state);
      this.setDraft(live.question);
      this.publish({ refusal, withdrawn: this.withdrawnOf(live), ...(failure?.allowance ? { allowance: failure.allowance } : {}) });
      return;
    }
    if (end.state === 'failed' && end.code === 'host-fault') {
      this.publish({ fault: 'no-answer' });
      return;
    }
    const refusal = end.state === 'failed' ? refusalOf(failure?.code === end.code ? failure : { source: 'engine', code: end.code }) : null;
    this.publish({ refusal: refusal && refusal.state !== 'did-not-answer' ? refusal : this.standing() });
    if (failure?.allowance) this.publish({ allowance: failure.allowance });
  }

  // What a turn taken back gives the field: its question and picture, the conversation it was asked in where that still
  // stands, and what it was about.
  withdrawnOf(live) {
    const { lease } = live;
    return { question: live.question, picture: live.picture, thread: lease.threadStands ? lease.turn.thread : null,
      about: { treeId: lease.about, stepId: lease.step } };
  }

  // A run that rejected: the engine reported the host's fault once. A turn whose record the host opened and never handed
  // the engine is taken back, so no record stays running and the question returns to the field; one whose taking back the
  // record refused stands, failed.
  async broke(error, live) {
    if (this.running !== live) return;
    const { lease } = live;
    if (!lease.opened && !lease.withdrawn && lease.tools !== null) {
      try {
        await this.host.withdraw(lease);
        if (lease.withdrawn) {
          this.setDraft(live.question);
          this.publish({ withdrawn: this.withdrawnOf(live) });
        }
      } catch (withdrawing) {
        this.storageFault(withdrawing);
      }
    }
    this.publish({ fault: 'no-answer' });
  }

  // A store that failed; a write refused because the seat changed under it is no failure, and a refusal of the turn's own
  // record is the host's, which reported it.
  storageFault(error) {
    if (!(error instanceof HostUnavailable) && !(error instanceof HostRefused)) this.tells.fault('storage', error);
  }

  // Coach engine §5: Stop takes effect before the next round or the next call; the round in flight is read to its end.
  stop() {
    if (!this.running || this.snapshot.stopping) return;
    this.runner.stop();
    this.tells.stopped();
    this.publish({ stopping: true });
  }

  // The seat is about to change (Coach engine §5): the turn running here ends `interrupted` now, while its replica still
  // takes the write, and the pass goes with the seat. What else Coach kept goes when the seat itself changes
  // (`leaveSeat`).
  async seatWillChange() {
    try { await this.runner.seatWillChange(); }
    catch (error) { if (!(error instanceof HostUnavailable)) throw error; }
  }

  // History's delete (board 11.7): the conversation and its proposals, held as any roadmap delete is. `deleted` carries
  // the Undo of the hold, which answers whether it brought the conversation back; `answering` where its turn runs on this
  // page, which keeps it; `gone` where the device draws no such conversation. A store that failed is reported and thrown.
  async deleteConversation(thread) {
    const records = this.records();
    const written = records.read(RoadmapScopes.account, (read) => threadAnswering(read, thread));
    if (written || this.running?.lease.turn.thread.equals(thread)) return { kind: 'answering' };
    let outcome;
    try { outcome = await records.act(new DeleteConversation(thread)); }
    catch (error) {
      this.storageFault(error);
      throw error;
    }
    if (outcome.kind !== 'committed') return { kind: 'gone' };
    return { kind: 'deleted', undo: () => records.cancelHeld(outcome.receipt.gestureId) };
  }

  // The room's Undo of one direct write (§6): the tool host takes it back and tells what it came to, and a write taken
  // back is its receipt's fate, so the receipt reads Undone on every device. It answers `undone`, `skipped` where a
  // later write stood in its way, or `unavailable` where the session that took the write no longer holds it; a write
  // this page offers no more, one already asked among them, is asked of nothing and answers null.
  async undo(write) {
    if (!this.snapshot.writes.includes(write)) return null;
    this.publish({ writes: Object.freeze(this.snapshot.writes.filter((each) => each !== write)) });
    const records = this.records();
    const outcome = await write.tools.undo(write.receipt);
    if (outcome !== 'undone') return outcome;
    // A receipt is on its message once its turn has ended: a fate asked while the turn still answers waits for that end,
    // and a turn that ends with no end written records none.
    if (this.running?.lease.turn.coach.equals(write.message)) this.running.fates.push(write.index);
    else await this.recordFate(records, write.message, write.index);
    return outcome;
  }

  // What became of a receipt's write, on its message under the seat the write was made under.
  async recordFate(records, message, receipt) {
    try { await records.act(new RecordWriteFate(message, { receipt, fate: 'undone' })); }
    catch (error) { this.storageFault(error); }
  }

  // The room's band of a write left with its Undo unasked: the page offers it no more.
  release(write) {
    if (!this.snapshot.writes.includes(write)) return;
    this.publish({ writes: Object.freeze(this.snapshot.writes.filter((each) => each !== write)) });
    write.tools.release(write.receipt);
  }

  refusing(refusal) {
    this.tells.askRefused(refusal.state);
    this.publish({ refusal });
    return null;
  }

  faulted(fault) {
    this.tells.askRefused(fault);
    this.publish({ fault });
    return null;
  }
}

// The page's one Roadmap Coach over the shell's sync engine. The AI transport is told the seat that asks, an account's
// or the browser's own signed out, and presents the page's one installation credential, which a signed-out seat asks its
// pass on; it asks the page's one store of the AI services' answers. A test gives `installation` and `aiServices` others.
const pages = new WeakMap();
export function roadmapCoachOf(engine, { installation = installationOf(API_BASE).credential, aiServices = aiServicesOf(API_BASE) } = {}) {
  let coach = pages.get(engine);
  if (!coach) {
    const profile = new RoadmapProfile();
    const tells = new RoadmapTurnTelemetry({ catalog: profile.catalog, outcomes: Object.keys(profile.words.refusals),
      truncated: () => coach.host.lastEnd?.truncated === true });
    coach = new RoadmapCoach({ engine, profile, telemetry: tells, aiServices,
      ai: new AiClient({ transport: new HttpAiTransport({ base: API_BASE, seat: () => coach.seat.kind, installation }), telemetry: tells }) });
    pages.set(engine, coach);
  }
  return coach;
}

// A sign-out begins: the page's Coach ends the turn it runs, and every other turn the device marks, another tab's or a
// closed one's, ends as its record holds it, while the account's replica still takes the write: `interrupted`, in the
// write that lets go of its mark, and the mark of a turn whose message is gone let go of.
export async function coachSignOutBegins(engine, coach = pages.get(engine)) {
  if (coach?.running) await coach.seatWillChange();
  const records = new SeatRecords(engine, engine.activeBinding(), DEVICE_ZONE);
  const marked = await records.act(new RecoverMark());
  for (const { message } of marked.result) {
    const id = new Id(message, CoachMessage);
    const ended = await records.act(new EndTurn(id, { state: 'interrupted' }));
    if (ended.kind === 'refused') await records.act(new ForgetRunningTurn(id));
  }
}

// A sign-out is decided: the rows Coach keeps on the account's replica that the finished sign-out takes with it.
export function coachRowsToForget(engine) {
  return new SeatRecords(engine, engine.activeBinding(), DEVICE_ZONE).read(RoadmapScopes.account, coachRowsAtSignOut);
}

// The seat is about to change, a sign-in binding the browser to an account among the ways: the turn this page runs ends
// before it does.
export async function coachSeatWillChange(engine, coach = pages.get(engine)) {
  await coach?.seatWillChange();
}
