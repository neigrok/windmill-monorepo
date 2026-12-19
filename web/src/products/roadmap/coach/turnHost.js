// Roadmap Coach §8 in the browser: what roadmap gives the Coach engine's turn. The turn's records are roadmap's acts in
// the person's `self/roadmap`, each committed under the seat the turn opened on and landing nowhere once that seat has
// changed. The context and the earlier conversation open the turn, the abilities run through the tool host over the
// room's standing roadmap, the answer's text is written at most once a second, and the end keeps the facts of the turn's
// calls and receipts (§9, INV-5).

import { jcs } from '../../../../../packages/api-contract/sync/reference/core/jcs.js';
import { HostRefused, HostUnavailable } from '../../../platform/agent/turn.js';
import { JsonSchema } from '../../../platform/domain-kit/abilities.js';
import { Id } from '../../../platform/domain-kit/entities.js';
import { ActionRunner, EngineReplica } from '../../../platform/domain-kit/runner.js';
import { ReplicaChanged } from '../../../platform/sync/engine.js';
import { AbilityCodes } from '../domain/abilities/answers.js';
import { StandingRoadmaps } from '../domain/abilities/standing.js';
import { CoachMessage, CoachPicture, CoachPictureRow, CoachProposal, CoachThread, Conversation, EndTurn, FailTurn, MintProposal, WithdrawTurn }
  from '../domain/conversation.js';
import { Roadmap } from '../domain/roadmaps.js';
import { RoadmapScopes } from '../domain/roadmapRules.js';
import { BeginRound, CoachCall, CoachReceipt, ForgetRunningTurn, RecordWriteFate, RecoverMark, RunningMark, StreamTurnText, turnsStillWritten, writersOwn }
  from '../domain/turnRecords.js';

// The ability a turn's own opening read is recorded as (§9).
const CONTEXT = 'context';
// The proposal's ability, which the tool host mints rather than runs.
const PROPOSE = 'propose_roadmap_change';
// The engine's own refusal of an ability the conversation is not offered, and the name such a call is recorded under: the
// engine hands the host no call it refused so.
const NOT_OFFERED = 'not-offered';
const UNOFFERED = 'unoffered';
// The fields of a step `update_node` writes.
const STEP_FIELDS = Object.freeze(['description', 'label', 'links']);

// A refusal of the turn's own record that is neither its record gone nor its turn ended: a fault of this browser's turn,
// which the host reports once a turn and the engine ends `host-fault`.
export class TurnRecordRefused extends HostRefused {
  constructor(code) { super(`the turn's record refused its own write: ${code}`); this.name = 'TurnRecordRefused'; this.code = code; }
}

// The person's records read and written under one seat alone, the engine's binding (`activeBinding()`): an act or a read
// under another is the seat having changed (`HostUnavailable`), as is an act the engine refuses because the seat moved
// while it waited, so nothing a turn or a card does outlives a change of account.
export class SeatRecords {
  constructor(engine, binding, zone) {
    this.engine = engine;
    this.binding = binding;
    this.port = new EngineReplica(engine);
    this.runner = new ActionRunner(this.port, engine.registry, zone);
  }

  onSeat() { if (this.engine.activeBinding() !== this.binding) throw new HostUnavailable('seat'); }

  // One of the domain's acts, as one commit.
  async act(action) {
    this.onSeat();
    try { return await this.runner.runAct(action, { binding: this.binding }); }
    catch (error) { throw error instanceof ReplicaChanged ? new HostUnavailable('seat') : error; }
  }

  read(scope, body) {
    this.onSeat();
    return this.runner.read(scope, body);
  }

  // The kit's Undo of an act, by the handle its receipt carries, answered once the engine has settled it. An account's copy
  // is settled by its server, where a later write another device made may still stand in its way, so its Undo is followed
  // as the copy changes until it has; the signed-out browser's own copy sends nothing until a sign-in adds its work, so its
  // Undo answers at once, as the device draws it. A seat that changes while it waits is the seat having changed.
  async undo(handle) {
    this.onSeat();
    const asked = await this.runner.undo(handle);
    if (asked.kind !== 'pending' || this.engine.getSnapshot().state !== 'bound') return asked;
    return new Promise((resolve, reject) => {
      const follow = () => {
        if (this.engine.activeBinding() !== this.binding) {
          stop();
          reject(new HostUnavailable('seat'));
          return;
        }
        const result = this.runner.inverseResult(asked.requestId);
        if (result.kind === 'pending') return;
        stop();
        resolve(result);
      };
      const stop = this.engine.observeEngine(follow);
      follow();
    });
  }

  cancelHeld(gestureId) {
    this.onSeat();
    return this.runner.cancelHeld(gestureId);
  }

  // An id from the device's random source, as the room's controls mint one.
  mintId(type) { return this.port.mintId(type, new Set()); }
}

// One direct write of a turn, as the room's band offers its Undo and the conversation shows its receipt: Coach's message,
// the receipt's place among the message's receipts, its facts (D-4), and the tool host's receipt through which its Undo
// goes, with the tool host that holds it.
class CoachWrite {
  constructor({ message, index, facts, receipt, tools }) {
    this.message = message;
    this.index = index;
    this.facts = facts;
    this.receipt = receipt;
    this.tools = tools;
    Object.freeze(this);
  }
}

// One turn's records and the seat it opened on: the engine's lease. `about` is the roadmap the conversation is about,
// null for all of the person's, `step` the step it started from, `writes` whether the person may write that roadmap as
// the turn opens, which decides what it is offered, `room` reads the room open on that roadmap now, null once it has left
// and for a conversation about all roadmaps, and `tools` is the tool host of its abilities, none for a turn read back
// after its page went away. The turn keeps the calls the engine asked the host of and the facts of its calls and receipts
// until its end writes them.
export class RoadmapTurn {
  /**
   * @param {{ turn: import('../domain/conversation.js').Turn, about?: string | null, step?: string | null, writes?: boolean, binding: string,
   *   room?: () => { owner: boolean } | null, tools?: import('./toolHost.js').RoadmapToolHost | null }} opened
   */
  constructor({ turn, about = null, step = null, writes = false, binding, room = () => null, tools = null }) {
    this.turn = turn;
    this.turnId = String(turn.coach.record);
    this.about = about;
    this.step = step;
    this.writes = writes;
    this.binding = binding;
    this.room = room;
    this.tools = tools;
    this.asked = new Map();
    this.calls = tools === null ? null : [];
    this.receipts = tools === null ? null : [];
    this.opened = false;
    this.withdrawn = false;
    this.threadStands = true;
    this.committedText = '';
    this.committedAt = Number.NEGATIVE_INFINITY;
    this.trailing = null;
    this.refusalTold = false;
    // Resolved once the engine holds the turn's lock and has taken this lease, or the run ended without it.
    this.held = new Promise((resolve) => { this.hold = resolve; });
  }
}

export class RoadmapTurnHost {
  constructor({ engine, catalog, profile, telemetry, zone, newPictureId, now = () => performance.now(), timers = globalThis, textEvery = 1000 }) {
    Object.assign(this, { engine, catalog, profile, telemetry, zone, newPictureId, now, timers, textEvery });
    this.next = null;
    // The turn the engine runs now, which a call it refuses at its gate is recorded on.
    this.current = null;
    this.live = null;
    // How the turn the engine last ran ended, for what its telemetry says of it; none where it never reached its end.
    this.lastEnd = null;
    this.listeners = new Set();
    this.wrote = () => {};
    // The call a turn runs now, `{ name, input }`, told as each call begins, for the field's step line and the mark Coach writes.
    this.calling = () => {};
  }

  // The turn the engine opens or recovers next under this id: written by the send that admitted it, or named by a mark a
  // closed tab left.
  prepare(lease) { this.next = lease; }

  // What the page draws on the running message at every delta, ahead of what its record holds.
  subscribe(listener) { this.listeners.add(listener); return () => this.listeners.delete(listener); }

  answering(live) {
    this.live = live;
    for (const listener of this.listeners) listener();
  }

  records(binding) { return new SeatRecords(this.engine, binding, this.zone); }

  // One act of the turn's records under its seat. A refusal of the turn's own record is no outcome of any call: gone, a
  // conversation deleted elsewhere took it, and its mark is let go of; final, its writer or a sign-out ended it already;
  // anything else is this browser's fault, told once a turn however many of its writes the record refuses.
  async run(lease, action) {
    const records = this.records(lease.binding);
    const outcome = await records.act(action);
    if (outcome.kind !== 'refused') return outcome.result;
    const { refusal } = outcome;
    if (refusal.kind === 'gone') {
      await records.act(new ForgetRunningTurn(lease.turn.coach));
      throw new HostUnavailable('gone');
    }
    const code = refusal.kind === 'other' ? refusal.refused.code : refusal.kind;
    if (code === 'turn-final') throw new HostUnavailable('ended');
    const refused = new TurnRecordRefused(code);
    if (!lease.refusalTold) this.telemetry.fault('refusal', refused);
    lease.refusalTold = true;
    throw refused;
  }

  async open(input) {
    const lease = this.next?.turnId === input.turnId ? this.next : null;
    this.next = null;
    this.lastEnd = null;
    if (lease === null) throw new HostUnavailable('gone');
    lease.hold();
    this.current = lease;
    this.answering({ message: lease.turn.coach, text: '' });
    const records = this.records(lease.binding);
    const told = lease.tools.context(lease.step);
    lease.calls.push(RoadmapTurnHost.contextCall(told, lease.about));
    const { earlier, rows } = records.read(RoadmapScopes.account, (read) => {
      const conversation = Conversation.read(read, lease.turn.thread);
      const sent = conversation?.messages.find((message) => message.id.equals(lease.turn.person))?.pictures ?? [];
      return { earlier: conversation?.earlier(lease.turn) ?? [],
        rows: sent.map((picture) => CoachPictureRow.decode(picture.id, read.device(CoachPicture.rowKey(picture.id)))) };
    });
    // The AI service holds a picture for the turn under an id this turn mints, so each turn uploads its picture once: the
    // copy the model reads, never the original.
    const pictures = rows.filter((row) => row !== null).map((row) => ({ pictureId: this.newPictureId(), mediaType: 'image/jpeg',
      bytes: Uint8Array.from(atob(row.model), (character) => character.charCodeAt(0)) }));
    lease.opened = true;
    return { lease, history: this.profile.history(earlier), context: 'result' in told ? [this.profile.context(told.result, lease.about)] : [], pictures };
  }

  // The context as the turn's first call records it: of one roadmap the steps it was told of and how many are done, of all
  // roadmaps how many it was told of; refused, the refusal's code.
  static contextCall(told, about) {
    if (!('result' in told)) return new CoachCall({ ability: CONTEXT, treeId: about, outcome: told.refused.code });
    const { result } = told;
    if (about === null) return new CoachCall({ ability: CONTEXT, treeId: null, steps: result.trees.length });
    return new CoachCall({ ability: CONTEXT, treeId: about, steps: result.counts?.total ?? result.steps.length,
      done: result.counts?.done ?? result.completed.length });
  }

  // Coach engine §5, the process ends: the turn its mark names, while this replica has not ended it, with the round the
  // mark holds. A row that is no mark is let go of on the way.
  async recover(turnId) {
    const lease = this.next?.turnId === turnId ? this.next : null;
    this.next = null;
    this.lastEnd = null;
    if (lease === null) return null;
    lease.hold();
    const records = this.records(lease.binding);
    await records.act(new RecoverMark());
    const found = records.read(RoadmapScopes.account, (reader) => {
      const mark = RunningMark.all(reader).find((each) => String(each.message.record) === turnId) ?? null;
      const message = mark && reader.repository(CoachMessage).find(mark.message, 'drawn');
      return message && { mark, message, own: writersOwn(message, reader.replica, true) };
    });
    if (!found) return null;
    lease.opened = true;
    lease.committedText = found.message.text;
    const state = found.own ? 'running' : found.message.state;
    if (state === 'running') this.answering({ message: found.message.id, text: found.message.text });
    return { lease, state, text: found.message.text, mark: { turnId, callId: found.mark.callId, textBytesBeforeRound: found.mark.bytesBefore } };
  }

  // Coach engine §5 step 3.2: the text so far and the round's mark, in one write.
  async beginRound(lease, text, mark) {
    this.stopTrailing(lease);
    await this.run(lease, new BeginRound(lease.turn.coach, { callId: mark.callId, text }));
    lease.committedText = text;
    lease.committedAt = this.now();
  }

  // The page draws every delta; the record takes the words at most once a second (§8), and the words a pause leaves when
  // that second comes round.
  async text(lease, text) {
    this.answering({ message: lease.turn.coach, text });
    const wait = lease.committedAt + this.textEvery - this.now();
    if (wait <= 0) return this.commit(lease, text);
    if (lease.trailing !== null) return undefined;
    lease.trailing = this.timers.setTimeout(() => {
      lease.trailing = null;
      const live = this.live?.message.equals(lease.turn.coach) ? this.live.text : null;
      if (live === null) return;
      // A write the seat's change overtook is no failure, and a refusal of the turn's own record was reported as one.
      this.commit(lease, live).catch((error) => {
        if (!(error instanceof HostUnavailable) && !(error instanceof HostRefused)) this.telemetry.fault('storage', error);
      });
    }, wait);
    return undefined;
  }

  async commit(lease, text) {
    lease.committedAt = this.now();
    if (text === lease.committedText) return;
    await this.run(lease, new StreamTurnText(lease.turn.coach, text));
    lease.committedText = text;
  }

  // The gate's rules the engine asks of the host (Coach engine §6, Roadmap Coach §8). Seat: every ability of catalog
  // roadmap/1 admits both seats. Shape: the input against the ability's schema. Product: a conversation about a roadmap
  // whose room has left takes no call; Owner, an ability that writes or proposes needs the roadmap's owner, as the room
  // open on it says now; and Scope, a direct write names the conversation's roadmap. A roadmap the person's list does not
  // hold is the ability's to answer, as unknown, still arriving or another's (§6.1).
  async check(lease, rule, call) {
    lease.asked.set(call.id, call);
    const ability = this.catalog.ability(call.name);
    if (ability === null) return NOT_OFFERED;
    if (rule === 'seat') return null;
    if (rule === 'shape') return new JsonSchema(ability.input).fault(call.input) === null ? null : AbilityCodes.invalidInput;
    const room = lease.room();
    if (lease.about !== null && room === null) return AbilityCodes.roadmapNotReady;
    if (ability.kind === 'read') return null;
    if (lease.about !== null && room.owner !== true) return AbilityCodes.notOwner;
    const named = call.input.treeId;
    if (ability.agent !== 'runs' || lease.about === null || named === lease.about) return null;
    const listed = this.records(lease.binding).read(RoadmapScopes.account, (read) => read.repository(Roadmap).find(new Id(named, Roadmap), 'drawn'));
    return listed === null ? null : AbilityCodes.outOfScope;
  }

  // A call the engine's gate refused, as the turn records it (§9): the call with the code it was refused with. One for an
  // ability the conversation is not offered never reached the host, so it is recorded without its name.
  refused({ id, code }) {
    const lease = this.current;
    if (!lease?.calls) return;
    const call = lease.asked.get(id);
    lease.calls.push(call ? RoadmapTurnHost.callOf(call, code, null) : new CoachCall({ ability: UNOFFERED, outcome: code }));
  }

  // One admitted call, run on the device's copy through the tool host, or minted for a proposal, and recorded as a fact:
  // the ability, its roadmap and how it came out; of a write that landed, its receipt, which the page is told of. Before
  // the call's own synchronous task begins, the turn must still be its writer's, this device's mark naming a message
  // nobody ended, or it ends here, as a sign-out begun in another tab leaves it; and a conversation about a roadmap whose
  // room has left runs nothing more.
  async execute(lease, identity, call) {
    if (this.engine.activeBinding() !== lease.binding) throw new HostUnavailable('seat');
    const written = this.records(lease.binding).read(RoadmapScopes.account, (read) => turnsStillWritten(read).some(({ mark }) => mark.message.equals(lease.turn.coach)));
    if (!written) throw new HostUnavailable('ended');
    if (lease.about !== null && lease.room() === null) {
      lease.calls.push(RoadmapTurnHost.callOf(call, AbilityCodes.roadmapNotReady, null));
      return { ok: false, code: AbilityCodes.roadmapNotReady };
    }
    this.calling(call);
    const before = call.name === 'update_node' ? RoadmapTurnHost.stepFields(lease.tools.standing(), call.input) : null;
    const { answer, receipt } = call.name === PROPOSE
      ? { ...await lease.tools.propose(call.input, { thread: lease.turn.thread, message: lease.turn.coach }), receipt: null }
      : await lease.tools.run(call.name, call.input);
    if ('refused' in answer) {
      lease.calls.push(RoadmapTurnHost.callOf(call, answer.refused.code, null));
      return { ok: false, code: answer.refused.code };
    }
    lease.calls.push(RoadmapTurnHost.callOf(call, 'ok', call.name === PROPOSE ? null : answer.result));
    if (receipt !== null && lease.receipts.length <= RecordWriteFate.receipts.last) {
      const facts = RoadmapTurnHost.factsOf(call, receipt, before, lease.tools.standing());
      lease.receipts.push(facts);
      this.wrote(new CoachWrite({ message: lease.turn.coach, index: lease.receipts.length - 1, facts, receipt, tools: lease.tools }));
    }
    return { ok: true, content: jcs(answer.result) };
  }

  // A step's label, description and web links as the standing roadmap shows them, in canonical form, by field; none
  // where it shows no such step.
  static stepFields(standing, { treeId, nodeId }) {
    const opened = StandingRoadmaps.of(standing).open(treeId, treeId);
    if (!('roadmap' in opened) || opened.roadmap.shown(nodeId) === undefined) return null;
    const step = opened.roadmap.step(nodeId, STEP_FIELDS);
    return Object.fromEntries(STEP_FIELDS.map((field) => [field, jcs(step[field])]));
  }

  // One call as the turn records it (§9): of a read, how many steps, completions or rows it answered, of a roadmap's read
  // that answered each step's state how many are done, the steps it named and the fields it asked for; nothing of what it
  // answered.
  static callOf(call, outcome, answer) {
    // A call the gate refused for its shape may carry anything as its input, nothing among them.
    const input = call.input !== null && typeof call.input === 'object' ? call.input : {};
    const names = (key) => (Array.isArray(input[key]) && input[key].every((name) => typeof name === 'string') ? input[key] : null);
    const answered = ['steps', 'completed', 'trees'].map((list) => answer?.[list]).find(Array.isArray) ?? null;
    const states = call.name === 'get_tree' && Array.isArray(answer?.steps) ? answer.steps.map((step) => step.state ?? null) : null;
    return new CoachCall({ ability: call.name, treeId: typeof input.treeId === 'string' ? input.treeId : null, outcome,
      steps: answered === null ? null : answered.length,
      done: states === null || states.includes(null) ? null : states.filter((state) => state === 'complete').length,
      nodeIds: names('nodeIds')?.slice(0, CoachCall.nodeIds) ?? null, fields: names('fields') });
  }

  // D-4: the facts of a write that landed, read over the standing roadmap as the write left it: the step's label, and
  // what changed; of a step's fields, those whose value differs from what the step held before the write (`before`).
  static factsOf(call, receipt, before, standing) {
    const opened = StandingRoadmaps.of(standing).open(receipt.treeId, receipt.treeId);
    const label = (id) => ('roadmap' in opened ? opened.roadmap.shown(id)?.label : undefined) ?? '';
    const { input } = call;
    const written = { ability: receipt.ability, treeId: receipt.treeId, nodeId: receipt.nodeId, label: label(receipt.nodeId) };
    if (receipt.ability === 'set_progress') return new CoachReceipt({ ...written, change: input.status === 'complete' ? 'completed' : 'reset' });
    if (receipt.ability === 'create_node') return new CoachReceipt({ ...written, change: 'created', prerequisites: (input.prerequisites ?? []).map(label) });
    if (receipt.ability === 'connect') return new CoachReceipt({ ...written, change: 'linked', prerequisites: [label(input.prerequisiteId)] });
    const after = RoadmapTurnHost.stepFields(standing, input);
    return new CoachReceipt({ ...written, change: 'changed', fields: STEP_FIELDS.filter((field) => before?.[field] !== after?.[field]), items: input.subtasks ?? [] });
  }

  // §7 A proposal minted in the person's records under `binding`, as Coach's message of the turn naming it; false where
  // the records took nothing. The turn's own message gone ends the turn.
  async mint(binding, { proposal, treeId, thread, message, changes, base }) {
    const records = this.records(binding);
    const outcome = await records.act(new MintProposal({ proposal: new Id(proposal, CoachProposal), treeId, thread, message, changes, base }));
    if (outcome.kind !== 'refused') return true;
    if (outcome.refusal.kind !== 'gone') return false;
    await records.act(new ForgetRunningTurn(message));
    throw new HostUnavailable('gone');
  }

  // Coach engine §5 step 5: the end, in one write that clears the mark, with the facts the turn kept, or `failed`
  // `host-fault` where the record refused it. A code is recorded in the registry's pattern, its underscores as hyphens. It
  // answers that end, with the text and `truncated` the record holds.
  async end(lease, end) {
    this.stopTrailing(lease);
    try {
      const took = await this.settle(lease, new EndTurn(lease.turn.coach, { state: end.state, text: end.text, truncated: end.truncated,
        refusal: end.code === null ? null : end.code.replaceAll('_', '-'),
        calls: lease.calls?.map((call) => call.json) ?? null, receipts: lease.receipts?.map((receipt) => receipt.json) ?? null }));
      const held = this.records(lease.binding).read(RoadmapScopes.account, (read) => read.repository(CoachMessage).find(lease.turn.coach, 'drawn'));
      if (held === null) throw new HostUnavailable('gone');
      this.lastEnd = { state: held.state, text: held.text, truncated: held.truncated, code: took ? end.code : 'host-fault' };
      return this.lastEnd;
    } finally {
      if (this.current === lease) this.current = null;
      if (this.live?.message.equals(lease.turn.coach)) this.answering(null);
    }
  }

  // A turn's end or withdrawal the record refused still ends the turn: `FailTurn`, its state alone, with the mark cleared.
  // Where the record refuses even that, the mark lets go of the turn, for another device's sweep to end, and the turn is
  // the host's no more. It answers whether the record took the write asked.
  async settle(lease, ending) {
    for (const action of [ending, new FailTurn(lease.turn.coach)]) {
      try {
        await this.run(lease, action);
        return action === ending;
      } catch (error) {
        if (!(error instanceof TurnRecordRefused)) throw error;
      }
    }
    await this.records(lease.binding).act(new ForgetRunningTurn(lease.turn.coach));
    throw new HostUnavailable('let-go');
  }

  // A turn refused before its answer began never happened: its records go, held as any roadmap delete is. Where the record
  // refuses that, the turn stands, failed as a refused end leaves it, and is not withdrawn.
  async withdraw(lease) {
    this.stopTrailing(lease);
    try {
      lease.withdrawn = await this.settle(lease, new WithdrawTurn(lease.turn));
      if (lease.withdrawn) lease.threadStands = this.records(lease.binding).read(RoadmapScopes.account, (read) => read.repository(CoachThread).find(lease.turn.thread, 'drawn') !== null);
    } finally {
      if (this.current === lease) this.current = null;
      if (this.live?.message.equals(lease.turn.coach)) this.answering(null);
    }
  }

  stopTrailing(lease) {
    if (lease.trailing === null) return;
    this.timers.clearTimeout(lease.trailing);
    lease.trailing = null;
  }
}
