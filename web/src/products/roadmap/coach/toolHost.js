// Roadmap Coach §6, INV-2: the tool host over the device's copy. A call is one synchronous task up to the room's door: it
// reads the standing roadmap as the room shows it now (D-2), decides through the ability, and hands the write at once to
// the room's own door, structure as the room's gesture through its session and a mark through its mark door. So no change
// the room shows comes between the check and the write, and the write is saved, sent, merged and refused as the person's
// own, the door deciding it again over the device's copy as it commits. The door then says what it wrote: a write it
// refused or could not store is `roadmap-not-ready`, one that changed nothing `no-change`, never a success, and such a
// write leaves nothing to undo. A write answers with its receipt (D-4), which carries its Undo.
//
// A call tells no product event and reports nothing itself: the turn's engine tells each call it runs
// (`roadmap_coach_ability`), a direct write's one product event, and reports, once, anything that throws out of one, as it
// does for gym's Coach (§13). A write the door wrote tells the room's Activity the row the room's Board tells of the same
// change (R-7). An Undo runs outside a turn, so the host tells what each came to (`roadmap_coach_write_undone`).

import catalogFile from '../../../../../packages/api-contract/roadmap/catalog.json' with { type: 'json' };
import { Catalog, JsonSchema } from '../../../platform/domain-kit/abilities.js';
import { precondition } from '../../../platform/domain-kit/values.js';
import { track as trackEvent } from '../../../telemetry/beacon.js';
import { AbilityCodes, refusal } from '../domain/abilities/answers.js';
import { readContext } from '../domain/abilities/context.js';
import { ProposalAbilities } from '../domain/abilities/proposals.js';
import { ReadAbilities } from '../domain/abilities/reads.js';
import { StandingRoadmaps, seenStamps } from '../domain/abilities/standing.js';
import { WriteAbilities } from '../domain/abilities/writes.js';
import { inverseOutcome } from '../room/ReplicaSession.js';

// The room's gesture a direct write's acts are, the whole write one gesture and so one act (`ReplicaSession.actsOf`): a
// new step, a link, or an edit of one step's fields with the items it adds to the end of the step's checklist.
function gestureOf(writes) {
  const [{ action, input }] = writes;
  if (action === 'CreateStep') return { kind: 'CreateNode', id: input.id, ...input.step, prerequisites: input.prerequisites };
  if (action === 'ChangePrerequisites') return { kind: 'AddEdge', from: input.add[0], to: input.step };
  precondition(writes.every((write) => ['ChangeStep', 'AddSubtask'].includes(write.action) && write.input.step === input.step), 'an edit writes one step');
  const subtasks = writes.filter((write) => write.action === 'AddSubtask').map((write) => write.input.label);
  return { kind: 'EditNode', id: input.step, ...writes.find((write) => write.action === 'ChangeStep')?.input.changes, ...(subtasks.length ? { subtasks } : {}) };
}

// The status each mark puts on its step.
const MARKS = Object.freeze({ Complete: 'complete', Reset: 'none' });

// The code a write the door wrote nothing of is refused with: one it refused at its commit, or did not store, and one in
// which the domain found nothing to change.
const WROTE_NOTHING = Object.freeze({ refused: AbilityCodes.roadmapNotReady, unchanged: AbilityCodes.noChange });

// What an Undo came to, once the engine has settled it, as the host tells it: the room's `applied` is the write undone.
const UNDONE = Object.freeze({ applied: 'undone', skipped: 'skipped', unavailable: 'unavailable' });

// D-4: one direct write, for the conversation's receipt, and the room's receipt of its act (`room`) with the session that
// took it (`session`), through which its Undo goes, held in this process's memory.
export class WriteReceipt {
  constructor({ ability, treeId, nodeId, room, session }) {
    this.ability = ability;
    this.treeId = treeId;
    this.nodeId = nodeId;
    this.room = room;
    this.session = session;
    Object.freeze(this);
  }
}

// `session` reads, at each call, the session of the room open on the conversation's roadmap (`ReplicaSession`), null where
// no room can take a write, `standing` reads the standing roadmap as the room shows it now, `activity` is the room's
// Activity (`useActivity`'s `emit`), `about` is the roadmap the conversation is about, null for all of the person's,
// `records` the person's Coach records, whose `mint` writes a
// proposal as `MintProposal` does and says whether it wrote it, and `mintProposalIds` the device's random source of the ids
// a proposal mints, its own and one for each new step or kind, by type. A host serves one turn: it keeps what the turn's
// context and reads saw (§5) and the roadmaps the turn has proposed about (§8).
export class RoadmapToolHost {
  constructor({ session, standing, activity, about, mintProposalIds, records = null, catalog = new Catalog(catalogFile),
    abilities = { ...ReadAbilities, ...WriteAbilities }, mint = () => session().mintStepId(), track = trackEvent }) {
    precondition(typeof mintProposalIds === 'function', 'a tool host is given the source of a proposal\'s ids');
    this.session = session;
    this.standing = standing;
    this.activity = activity;
    this.about = about;
    this.records = records;
    this.catalog = catalog;
    this.abilities = abilities;
    this.mint = mint;
    this.mintProposalIds = mintProposalIds;
    this.track = track;
    this.seen = [];
    this.proposed = [];
  }

  // §5 The context the turn is told, read over the standing roadmap as it is now: what it saw is noted as a read's is.
  context(step) {
    const standing = this.standing();
    const context = readContext(standing, { about: this.about, step });
    if ('result' in context) this.seen.push(...seenStamps(standing, this.about, context.result));
    return context;
  }

  // §7 `propose_roadmap_change`: the proposal decided over the standing roadmap as it is now, against what the turn saw and
  // the roadmaps it has proposed about, and minted at once in the person's records as Coach's message `message` of the
  // conversation `thread` naming it. A mint the records refuse wrote nothing: `roadmap-not-ready`, as a door that wrote
  // nothing is.
  async propose(input, { thread, message }) {
    precondition(this.records !== null, 'a host that proposes holds the person\'s records');
    const decided = ProposalAbilities.propose_roadmap_change(this.standing(), input, this.about, this.mintProposalIds, this.seen, this.proposed);
    if (!('proposal' in decided)) return { answer: decided };
    const minted = await this.records.mint({ proposal: decided.result.proposalId, treeId: input.treeId, thread, message,
      changes: decided.proposal.changes, base: decided.proposal.base });
    if (!minted) return { answer: refusal(AbilityCodes.roadmapNotReady, input.treeId) };
    this.proposed.push(input.treeId);
    return { answer: { result: decided.result } };
  }

  // One call of an ability the catalog runs on the copy: `{ answer, receipt }`, the answer as the model reads it (`result`
  // or `refused`) and, for a write that landed, its receipt. An input outside the ability's schema never reaches it, and
  // a write decided while no room's session can take it is `roadmap-not-ready`, as a door that wrote nothing is.
  // Whatever throws in the call, reading the standing roadmap, the ability or the room's door, throws out of it.
  async run(name, input) {
    const ability = this.catalog.ability(name);
    precondition(ability?.agent === 'runs' && Object.hasOwn(this.abilities, name), `the tool host runs ${name}`);
    if (new JsonSchema(ability.input).fault(input) !== null) return { answer: refusal(AbilityCodes.invalidInput), receipt: null };
    const standing = this.standing();
    const decided = this.abilities[name](standing, input, this.about, this.mint);
    if ('result' in decided && !('writes' in decided)) this.seen.push(...seenStamps(standing, input.treeId ?? null, decided.result));
    if (!('writes' in decided)) return { answer: decided, receipt: null };
    const session = this.session();
    if (session === null) return { answer: refusal(AbilityCodes.roadmapNotReady, input.nodeId), receipt: null };
    const room = this.handOver(session, decided.writes);
    const landed = room === null ? 'refused' : await landing(room);
    if (landed !== 'written') {
      if (room !== null) session.forget(room);
      return { answer: refusal(WROTE_NOTHING[landed], input.nodeId), receipt: null };
    }
    this.tellActivity(name, input, standing);
    const nodeId = decided.result.nodeId ?? input.nodeId;
    // §7 The step the turn wrote is what the turn holds since: a proposal over the field it just wrote folds.
    this.seen.push(...seenStamps(this.standing(), input.treeId, { steps: [{ id: nodeId }] }));
    return { answer: { result: decided.result }, receipt: new WriteReceipt({ ability: name, treeId: input.treeId, nodeId, room, session }) };
  }

  // R-7: the Activity row the room's Board tells of the same change, the person's own and told silently, as the person is
  // in the conversation, not on the canvas. Of the direct writes only a new name has one, in the step's hue: the Board
  // tells none of a step's words, a new step, a link or a subtask, and a mark's rows come as the room adopts the copy's
  // marks.
  tellActivity(name, input, standing) {
    if (name !== 'update_node' || input.label === undefined) return;
    const step = StandingRoadmaps.of(standing).open(input.treeId, this.about).roadmap.shown(input.nodeId);
    if (step.label === input.label) return;
    this.activity({ verb: 'renamed', nodeId: input.nodeId, label: input.label, kind: step.color }, { silent: true });
  }

  // A direct write handed to the door of the room's session at once, as one act, answering the room's receipt of it, or
  // null where the door refused it at once. A write of the person's own overlay alone keeps its Undo out of the room's stack, as the
  // room's own marks and workspace edits are: a mark through its mark door, and items added to a checklist as the room's
  // gesture kept for this receipt. A structure act is the room's gesture on its stack, the items it adds with it parts of
  // the one act.
  handOver(session, writes) {
    precondition(writes.every(({ input }) => input.tree === session.treeId), 'a direct write reaches the room open on its roadmap');
    const [{ action, input }] = writes;
    const status = MARKS[action];
    if (status) return session.markUndoably(input.step, status);
    const gesture = gestureOf(writes);
    return writes.every((write) => write.action === 'AddSubtask') ? session.keepUndoably(gesture) : session.dispatch(gesture);
  }

  // Takes back one direct write by the room's Undo of its act, which spares anything written since: a structure act, and
  // a mark, which is put back unless the person has marked the step since; a completion's first date is not restored.
  // Answers, once the engine has settled the Undo, which waits for the server where the server settles it, what it came
  // to: `undone`, `skipped` where a later write stood in its way, or `unavailable` where the session that took the write
  // no longer holds it.
  async undo(receipt) {
    const asked = receipt.session.revert(receipt.room);
    const outcome = UNDONE[asked === false ? 'unavailable' : inverseOutcome(await asked)];
    this.track('roadmap_coach_write_undone', { ability: receipt.ability, outcome });
    return outcome;
  }

  // The room's band of a receipt left with its Undo unasked: a write kept out of the room's stack lets go of its act,
  // which nothing else reaches; a structure act stays on the stack, where the person's ⌘Z still reaches it.
  release(receipt) {
    if (receipt.session.kept.includes(receipt.room)) receipt.session.forget(receipt.room);
  }
}

// What the door wrote of a receipt's act: `written`, `unchanged` where the domain found nothing to change, or `refused`
// where it refused the act at its commit or its store did not take it.
async function landing(room) {
  const [act, results] = await Promise.all([room.act, room.landed]);
  if (results === null) return 'refused';
  return act === null ? 'unchanged' : 'written';
}
