// @ts-check
// Roadmap Coach's records (roadmap-coach.md §9), kept in the person's `self/roadmap`: a conversation, its messages, the
// proposals and write fates they carry; the read of one conversation and of a roadmap's pending proposal; what a turn
// writes as it opens, ends, fails where the record refused its end, or is withdrawn before it began (§8); and a proposal
// minted (§7). A removal of any of them is held, as a roadmap's is, so one held delete can carry both.

import { Stamp } from '../../../../../packages/api-contract/sync/reference/core/stamp.js';
import { lengthIn } from '../../../../../packages/api-contract/sync/reference/core/values.js';
import { ActDecision } from '../../../platform/domain-kit/acts.js';
import { EntityType, Id, compareText } from '../../../platform/domain-kit/entities.js';
import { Plan } from '../../../platform/domain-kit/plans.js';
import { Refused } from '../../../platform/domain-kit/refusals.js';
import { Check, Valid } from '../../../platform/domain-kit/validation.js';
import { Path, TextSpec, Violation, precondition } from '../../../platform/domain-kit/values.js';
import { RoadmapChecks, RoadmapLimits, RoadmapRefusals, RoadmapScopes, RoadmapSpecs, gone, writeIn } from './roadmapRules.js';

/** @typedef {import('../../../platform/domain-kit/values.js').Json} Json */
/** @typedef {import('../../../platform/domain-kit/reading.js').Reader} Reader */
/** @typedef {import('../../../platform/domain-kit/time.js').Instant} Instant */
/** @typedef {'running' | 'interrupted' | 'completed' | 'declined' | 'failed' | 'stopped'} MessageState */
/** @typedef {{ thread: Id<CoachThreadValue>, person: Id<CoachMessageValue>, coach: Id<CoachMessageValue> }} Turn */

// The registry's patterns for a roadmap's id, for a minted id, a picture's and a proposal's among them, which a picture's
// device row's key repeats, and for a refusal code.
const TREE_ID = /^t_[0-9a-f]{16}$/u;
const MINTED_ID = /^[A-Za-z0-9_-]{8,64}$/u;
const CODE = /^[a-z][a-z0-9]*(-[a-z0-9]+)*$/u;

// The registry's rank: a terminal state beats running, and a writer's terminal state beats another device's interrupted.
export const MessageStates = Object.freeze({
  all: /** @type {readonly MessageState[]} */ (Object.freeze(['running', 'interrupted', 'completed', 'declined', 'failed', 'stopped'])),
  /** @param {MessageState} state */
  isTerminal: (state) => state !== 'running',
  /** @param {MessageState} state */
  isWritersTerminal: (state) => state !== 'running' && state !== 'interrupted',
  // A turn that ended so is told to the model with the next question, whether or not Coach finished it. A declined one is
  // not: the provider declines a conversation that still holds it.
  /** @param {MessageState} state */
  isRemembered: (state) => ['completed', 'failed', 'stopped', 'interrupted'].includes(state),
});

// One conversation: what it is about, a roadmap or every roadmap (`treeId` null), the step it started from, and its title.
export class CoachThreadValue {
  /** @param {Id<CoachThreadValue>} id @param {{ treeId?: string | null, stepId?: string | null, title: string }} values */
  constructor(id, { treeId = null, stepId = null, title }) {
    this.id = id;
    this.treeId = treeId;
    this.stepId = stepId;
    this.title = title;
    Object.freeze(this);
  }

  /** @param {{ stepId?: string | null, title?: string }} changes */
  with(changes) { return new CoachThreadValue(this.id, { treeId: this.treeId, stepId: this.stepId, title: this.title, ...changes }); }

  fields() { return { treeId: this.treeId, stepId: this.stepId, title: this.title }; }
}

/** @type {EntityType<CoachThreadValue, string>} */
export const CoachThread = new EntityType({
  type: 'coachThread', scope: RoadmapScopes.account, heldRemoval: true,
  decode: (f) => new CoachThreadValue(new Id(f.id, CoachThread), { treeId: f.optionalString('treeId'), stepId: f.optionalString('stepId'), title: f.string('title', '') }),
  checks: [
    new Check('treeId', (thread) => {
      const treeId = RoadmapSpecs.coachTreeId.applyOptional(thread.treeId, new Path('treeId'));
      if (treeId !== null && !TREE_ID.test(treeId)) throw new Violation(RoadmapSpecs.coachTreeId.path, new Path('treeId'), { kind: 'custom', custom: 'notATreeId' });
      return thread;
    }),
    new Check('stepId', (thread) => thread.with({ stepId: RoadmapSpecs.coachStep.applyOptional(thread.stepId, new Path('stepId')) })),
    new Check('title', (thread) => thread.with({ title: RoadmapSpecs.coachTitle.apply(thread.title, new Path('title')) })),
  ],
});

// §8 The bounds of a turn's first content, gym Coach's: the earlier conversation's last turns and the bytes it is put into
// words within; the original of a picture a device keeps, by its longest edge and its bytes; and the copy the model reads.
export const CoachTurnBounds = Object.freeze({
  historyTurns: 24,
  historyBytes: 24_000,
  pictureEdge: 4096,
  pictureBytes: 5 * 1024 * 1024,
  modelPictureEdge: 1568,
  modelPictureBytes: 1024 * 1024,
});

// A picture on a message: its id on the device that sent it while `localOnly`.
export class CoachPicture {
  /** @param {string} id @param {string} mediaType @param {boolean} [localOnly] */
  constructor(id, mediaType, localOnly = false) {
    this.id = id;
    this.mediaType = mediaType;
    this.localOnly = localOnly;
    Object.freeze(this);
  }

  /** @returns {Json} */
  get json() { return { id: this.id, mediaType: this.mediaType, ...(this.localOnly ? { localOnly: true } : {}) }; }

  /** @param {Path} at */
  validated(at) {
    const id = RoadmapSpecs.coachPictureId.apply(this.id, at.plus('id'));
    if (!MINTED_ID.test(id)) throw new Violation(RoadmapSpecs.coachPictureId.path, at.plus('id'), { kind: 'custom', custom: 'notAnId' });
    return new CoachPicture(id, RoadmapSpecs.coachMediaType.apply(this.mediaType, at.plus('mediaType')), this.localOnly);
  }

  // The device row that keeps a picture's original on the device that sent it.
  /** @param {string} id */
  static rowKey(id) { return `picture:${id}`; }

  /** @param {import('../../../platform/domain-kit/entities.js').Fields} f */
  static decode(f) { return new CoachPicture(f.string('id'), f.string('mediaType'), f.bool('localOnly', false)); }
}

// A picture as the device that sent it keeps it (§9), the value of its `picture:<id>` row: the original the person chose,
// with its type and its size in pixels, and the copy the model reads, a JPEG, each in base64. A turn's opening writes the
// row with its records (`OpenTurn`'s `kept`); only the model copy leaves the device, with the question it was sent with.
export class CoachPictureRow {
  /** @param {string} id @param {{ mediaType: string, width: number, height: number, original: string, model: string }} kept */
  constructor(id, { mediaType, width, height, original, model }) {
    this.id = id;
    this.mediaType = mediaType;
    this.width = width;
    this.height = height;
    this.original = original;
    this.model = model;
    Object.freeze(this);
  }

  // The row of a picture prepared for a question, each copy `{ mediaType, width, height, data }` within its bounds.
  /**
   * @param {string} id
   * @param {{ mediaType: string, width: number, height: number, data: string }} original
   * @param {{ width: number, height: number, data: string }} model
   */
  static of(id, original, model) {
    precondition(Math.max(original.width, original.height) <= CoachTurnBounds.pictureEdge
      && CoachPictureRow.bytes(original.data) <= CoachTurnBounds.pictureBytes, 'a picture keeps its original within its bounds');
    precondition(Math.max(model.width, model.height) <= CoachTurnBounds.modelPictureEdge
      && CoachPictureRow.bytes(model.data) <= CoachTurnBounds.modelPictureBytes, 'a picture sends its model copy within its bounds');
    return new CoachPictureRow(id, { mediaType: original.mediaType, width: original.width, height: original.height, original: original.data, model: model.data });
  }

  // The bytes a base64 text holds.
  /** @param {string} data */
  static bytes(data) { return Math.floor((data.length * 3) / 4) - (data.endsWith('==') ? 2 : data.endsWith('=') ? 1 : 0); }

  // The picture as the question's message names it.
  get picture() { return new CoachPicture(this.id, this.mediaType, true); }

  /** @returns {Json} */
  get json() { return { mediaType: this.mediaType, width: this.width, height: this.height, original: this.original, model: this.model }; }

  // The row a device holds under a picture's id; a value in any other shape is no picture.
  /** @param {string} id @param {Json} json */
  static decode(id, json) {
    if (json === null || typeof json !== 'object' || Array.isArray(json)) return null;
    const { mediaType, width, height, original, model } = json;
    const base64 = (/** @type {unknown} */ data) => typeof data === 'string' && data.length % 4 === 0 && /^[A-Za-z0-9+/]*={0,2}$/u.test(data);
    if (typeof mediaType !== 'string' || !Number.isSafeInteger(width) || !Number.isSafeInteger(height) || !base64(original) || !base64(model)) return null;
    return new CoachPictureRow(id, { mediaType, width: Number(width), height: Number(height), original: String(original), model: String(model) });
  }
}

/** @typedef {'person' | 'coach'} Role */

// One message: the person's question, or Coach's answer with the state of its turn, `truncated`, the code a turn that
// could not answer ended with, the proposal it minted (§7; a message about all roadmaps may mint more than one, and
// names the last, so a message's proposals are read by their `messageId`), and the calls and receipts its turn recorded as
// it ended (`turnRecords.js`), as facts, null until then.
export class CoachMessageValue {
  /**
   * @param {{ id: Id<CoachMessageValue>, threadId: Id<CoachThreadValue>, role: Role, replica?: string | null, text?: string, state?: MessageState,
   *   truncated?: boolean, refusal?: string | null, proposalId?: Id<CoachProposalValue> | null, pictures?: readonly CoachPicture[], at: Instant,
   *   calls?: readonly Json[] | null, receipts?: readonly Json[] | null }} message
   */
  constructor({ id, threadId, role, replica = null, text = '', state = 'running', truncated = false, refusal = null, proposalId = null, pictures = [], at,
    calls = null, receipts = null }) {
    this.id = id;
    this.threadId = threadId;
    this.role = role;
    this.replica = replica;
    this.text = text;
    this.state = state;
    this.truncated = truncated;
    this.refusal = refusal;
    this.proposalId = proposalId;
    this.pictures = Object.freeze([...pictures]);
    this.at = at;
    this.calls = calls === null ? null : Object.freeze([...calls]);
    this.receipts = receipts === null ? null : Object.freeze([...receipts]);
    Object.freeze(this);
  }

  /** @param {Partial<ConstructorParameters<typeof CoachMessageValue>[0]>} changes */
  with(changes) {
    return new CoachMessageValue({ id: this.id, threadId: this.threadId, role: this.role, replica: this.replica, text: this.text, state: this.state,
      truncated: this.truncated, refusal: this.refusal, proposalId: this.proposalId, pictures: this.pictures, at: this.at, calls: this.calls,
      receipts: this.receipts, ...changes });
  }

  get isCoach() { return this.role === 'coach'; }

  // An answer that stopped before Coach was done.
  get isUnfinished() { return this.isCoach && (this.truncated || this.state !== 'completed'); }

  // A person's message carries its conversation, role, text, pictures and moment only; Coach's names a proposal once it
  // has minted one.
  /** @returns {Record<string, Json>} */
  fields() {
    return { threadId: this.threadId.json, role: this.role, at: this.at.ms, text: this.text,
      ...(this.pictures.length ? { pictures: this.pictures.map((picture) => picture.json) } : {}),
      ...(this.isCoach ? { ...(this.replica === null ? {} : { replica: this.replica }), state: this.state, truncated: this.truncated, refusal: this.refusal,
        ...(this.proposalId === null ? {} : { proposalId: this.proposalId.json }), ...(this.calls === null ? {} : { calls: [...this.calls] }),
        ...(this.receipts === null ? {} : { receipts: [...this.receipts] }) } : {}) };
  }
}

/** @type {EntityType<CoachMessageValue, string>} */
export const CoachMessage = new EntityType({
  type: 'coachMessage', scope: RoadmapScopes.account, heldRemoval: true,
  decode: (f) => {
    const state = f.string('state', 'running');
    const calls = f.json('calls');
    const receipts = f.json('receipts');
    return new CoachMessageValue({ id: new Id(f.id, CoachMessage), threadId: f.ref('threadId', CoachThread),
      role: /** @type {Role} */ (f.string('role')), replica: f.optionalString('replica'),
      text: f.string('text', ''), state: MessageStates.all.find((known) => known === state) ?? 'running', truncated: f.bool('truncated', false),
      refusal: f.optionalString('refusal'), proposalId: f.optionalRef('proposalId', CoachProposal), pictures: f.optionalList('pictures', CoachPicture.decode) ?? [],
      at: f.instant('at'), calls: Array.isArray(calls) ? calls : null, receipts: Array.isArray(receipts) ? receipts : null });
  },
  checks: [
    new Check('role', (message) => { RoadmapSpecs.coachRole.apply(message.role, new Path('role')); return message; }),
    new Check('replica', (message) => { RoadmapSpecs.coachReplica.applyOptional(message.replica, new Path('replica')); return message; }),
    new Check('text', (message) => message.with({ text: RoadmapSpecs.coachText.apply(message.text, new Path('text')) })),
    new Check('refusal', (message) => {
      const refusal = RoadmapSpecs.coachRefusal.applyOptional(message.refusal, new Path('refusal'));
      if (refusal !== null && !CODE.test(refusal)) throw new Violation(RoadmapSpecs.coachRefusal.path, new Path('refusal'), { kind: 'custom', custom: 'notACode' });
      return message;
    }),
    new Check('proposalId', (message) => {
      const id = RoadmapSpecs.coachProposalId.applyOptional(message.proposalId === null ? null : String(message.proposalId.record), new Path('proposalId'));
      if (id !== null && !MINTED_ID.test(id)) throw new Violation(RoadmapSpecs.coachProposalId.path, new Path('proposalId'), { kind: 'custom', custom: 'notAnId' });
      return message;
    }),
    new Check('pictures', (message) => {
      RoadmapSpecs.coachPictures.apply([...message.pictures], new Path('pictures'));
      return message.with({ pictures: message.pictures.map((picture, index) => picture.validated(new Path(`pictures.${index}`))) });
    }),
  ],
});

/** @typedef {'pending' | 'applied' | 'rejected' | 'stale' | 'replaced'} ProposalState */

// A proposal (§7): the roadmap it changes, none where its record names none; the conversation and Coach's message that
// minted it; its changes, each new step and kind under its id; its base, the copy's stamp of every register they touch;
// its state, `pending` and then one of the four it never leaves; and whether the person undid it once applied. `undone`
// is the registry's first writer's, so only its Undo writes it, and nothing writes it while it is false.
export class CoachProposalValue {
  /**
   * @param {Id<CoachProposalValue>} id
   * @param {{ treeId: string | null, threadId: Id<CoachThreadValue>, messageId: Id<CoachMessageValue>, changes?: readonly Json[], base?: readonly Json[],
   *   state?: ProposalState, undone?: boolean }} values
   */
  constructor(id, { treeId, threadId, messageId, changes = [], base = [], state = 'pending', undone = false }) {
    this.id = id;
    this.treeId = treeId;
    this.threadId = threadId;
    this.messageId = messageId;
    this.changes = Object.freeze([...changes]);
    this.base = Object.freeze([...base]);
    this.state = state;
    this.undone = undone;
    Object.freeze(this);
  }

  /** @param {{ state?: ProposalState, undone?: boolean }} changes */
  with(changes) {
    return new CoachProposalValue(this.id, { treeId: this.treeId, threadId: this.threadId, messageId: this.messageId, changes: this.changes, base: this.base,
      state: this.state, undone: this.undone, ...changes });
  }

  /** @returns {Record<string, Json>} */
  fields() {
    return { treeId: this.treeId, threadId: this.threadId.json, messageId: this.messageId.json, changes: [...this.changes], base: [...this.base],
      state: this.state, ...(this.undone ? { undone: true } : {}) };
  }
}

const PROPOSAL_STATES = Object.freeze(['pending', 'applied', 'rejected', 'stale', 'replaced']);

/** @type {EntityType<CoachProposalValue, string>} */
export const CoachProposal = new EntityType({
  type: 'coachProposal', scope: RoadmapScopes.account, heldRemoval: true,
  decode: (f) => {
    const state = f.string('state', 'pending');
    const changes = f.json('changes');
    const base = f.json('base');
    return new CoachProposalValue(new Id(f.id, CoachProposal), { treeId: f.optionalString('treeId'), threadId: f.ref('threadId', CoachThread),
      messageId: f.ref('messageId', CoachMessage), changes: Array.isArray(changes) ? changes : [], base: Array.isArray(base) ? base : [],
      state: /** @type {ProposalState} */ (PROPOSAL_STATES.find((known) => known === state) ?? 'pending'), undone: f.bool('undone', false) });
  },
  checks: [
    new Check('changes', (proposal) => { RoadmapSpecs.coachProposalChanges.apply([...proposal.changes], new Path('changes'), (change) => change); return proposal; }),
  ],
});

// §7 The pending proposal about a roadmap, as the device draws its proposals: the latest born of those pending, by birth
// and then id, so where two devices each minted one before they synced the later stands; null where none is pending. An
// earlier pending one reads as replaced, which the next proposal minted about the roadmap writes, or an Apply or a Reject of it.
/** @param {Reader} read @param {string} treeId */
export function pendingProposal(read, treeId) {
  const proposals = read.repository(CoachProposal);
  /** @param {CoachProposalValue} proposal */
  const born = (proposal) => proposals.record(proposal.id.record, 'drawn')?.born ?? Stamp.UNSET;
  return proposals.all('drawn').filter((proposal) => proposal.treeId === treeId && proposal.state === 'pending')
    .sort((a, b) => Stamp.compare(born(b), born(a)) || compareText(String(b.id.record), String(a.id.record)))[0] ?? null;
}

/** @typedef {'undone' | 'refused'} Fate */

// §7 The step or kind a change touches, which is the row a person reads it in: a kind's change its kind's, any other its
// step's, the step that waits for a link, the step that stays for a merge.
/** @param {any} change @returns {{ subject: 'step' | 'kind', id: string }} */
export function touchedBy(change) {
  if (['add_kind', 'rename_kind', 'recolor_kind'].includes(change?.op)) return { subject: 'kind', id: change.kind ?? change.ref ?? '' };
  return { subject: 'step', id: change?.nodeId ?? change?.ref ?? '' };
}

// §7 How many changes a person counts in a record: one for each step or kind its changes touch, its review's rows.
/** @param {readonly Json[]} changes */
export function changesCounted(changes) {
  return new Set(changes.map((change) => { const { subject, id } = touchedBy(change); return `${subject} ${id}`; })).size;
}

// What became of one receipt's write after its turn ended (§6): undone, or refused by the server with its code, written
// by `RecordWriteFate` (`turnRecords.js`).
export class CoachWriteFateValue {
  /** @param {Id<CoachWriteFateValue>} id @param {{ messageId: Id<CoachMessageValue>, receipt: number, fate: Fate, code?: string | null }} values */
  constructor(id, { messageId, receipt, fate, code = null }) {
    this.id = id;
    this.messageId = messageId;
    this.receipt = receipt;
    this.fate = fate;
    this.code = code;
    Object.freeze(this);
  }

  /** @returns {Record<string, Json>} */
  fields() { return { messageId: this.messageId.json, receipt: this.receipt, fate: this.fate, code: this.code }; }
}

/** @type {EntityType<CoachWriteFateValue, string>} */
export const CoachWriteFate = new EntityType({
  type: 'coachWriteFate', scope: RoadmapScopes.account, heldRemoval: true, checks: [],
  decode: (f) => new CoachWriteFateValue(new Id(f.id, CoachWriteFate), { messageId: f.ref('messageId', CoachMessage), receipt: f.int('receipt'),
    fate: /** @type {Fate} */ (f.string('fate')), code: f.optionalString('code') }),
});

// §7 The device's own row naming a proposal it is applying, `applying:<proposal>`. Its `stamp` is null: the row is written
// in its act's own transaction, so its being there says the act landed.
export const ApplyingRow = Object.freeze({
  prefix: 'applying:',
  /** @param {Id<CoachProposalValue>} proposal */
  key: (proposal) => `applying:${proposal.record}`,
  value: Object.freeze({ stamp: null }),
});

// A proposal as the device shows it (§7): the state its record holds, but `replaced` where it is pending and not its
// roadmap's pending one, and `applied` where this device holds the row of its Apply, whose act landed.
/** @param {Reader} read @param {CoachProposalValue} proposal @returns {{ proposal: CoachProposalValue, state: string }} */
export function shownProposal(read, proposal) {
  if (read.device(ApplyingRow.key(proposal.id)) !== null) return { proposal, state: 'applied' };
  if (proposal.state === 'pending' && proposal.treeId !== null && !pendingProposal(read, proposal.treeId)?.id.equals(proposal.id)) {
    return { proposal, state: 'replaced' };
  }
  return { proposal, state: proposal.state };
}

// One conversation as the device draws it: none once the conversation is gone, its own delete still held included, so
// a removed conversation shows no message and no write fate before the server's consequences arrive.
export class Conversation {
  /**
   * @param {CoachThreadValue} thread @param {readonly CoachMessageValue[]} messages @param {readonly CoachWriteFateValue[]} fates
   * @param {readonly { proposal: CoachProposalValue, state: string }[]} [proposals]
   */
  constructor(thread, messages, fates, proposals = []) {
    this.thread = thread;
    // The messages in the order they were said: by moment, the person's before Coach's, then by id.
    this.messages = Object.freeze([...messages].sort((a, b) => a.at.ms - b.at.ms || Number(a.isCoach) - Number(b.isCoach) || Id.compare(a.id, b.id)));
    // Each message's write fates, in the messages' order, then by receipt and id.
    this.fates = Object.freeze(this.messages.flatMap((message) => fates.filter((fate) => fate.messageId.equals(message.id))
      .sort((a, b) => a.receipt - b.receipt || Id.compare(a.id, b.id))));
    // The proposals each message minted, in the messages' order, then by birth and id, as the device shows them.
    this.proposals = Object.freeze(this.messages.flatMap((message) => proposals.filter((shown) => shown.proposal.messageId.equals(message.id))));
    Object.freeze(this);
  }

  // §8 The earlier conversation a turn's first content carries: the last `historyTurns` turns the model is told, each a
  // question and Coach's answer to it, oldest first; the turn being opened is not among them. Its bytes are bounded where it
  // is put into words (`coach/profile.js`).
  /** @param {{ coach: Id<CoachMessageValue> }} turn */
  earlier(turn) {
    const told = this.messages.flatMap((answer, index) => {
      const question = this.messages[index - 1];
      if (!answer.isCoach || answer.id.equals(turn.coach) || !MessageStates.isRemembered(answer.state)) return [];
      if (question === undefined || question.isCoach) return [];
      return [[question, answer]];
    });
    return told.slice(-CoachTurnBounds.historyTurns).flat();
  }

  /** @param {Reader} read @param {Id<CoachThreadValue>} thread */
  static read(read, thread) {
    const found = read.repository(CoachThread).find(thread, 'drawn');
    if (found === null) return null;
    const messages = read.repository(CoachMessage).children(thread, 'threadId', 'drawn');
    const fates = messages.flatMap((message) => read.repository(CoachWriteFate).children(message.id, 'messageId', 'drawn'));
    const repository = read.repository(CoachProposal);
    /** @param {CoachProposalValue} proposal */
    const born = (proposal) => repository.record(proposal.id.record, 'drawn')?.born ?? Stamp.UNSET;
    const proposals = messages.flatMap((message) => repository.children(message.id, 'messageId', 'drawn')
      .sort((a, b) => Stamp.compare(born(a), born(b)) || Id.compare(a.id, b.id)));
    return new Conversation(found, messages, fates, proposals.map((proposal) => shownProposal(read, proposal)));
  }
}

// The mark of one turn (Coach engine D-6, roadmap-coach.md §8): the device row `runningTurn:<turnId>`, keyed by the
// Coach message the turn writes, holding the round in flight, `{callId, bytesBefore}`. Before the first round `callId`
// is null.
export const TurnMark = Object.freeze({
  /** @param {Id<CoachMessageValue>} message */
  key: (message) => `runningTurn:${message.record}`,
  opening: Object.freeze({ callId: null, bytesBefore: 0 }),
});

// §8 and Coach engine §5 step 1: in one write, the person's message, Coach's running message, a new conversation when
// none is named, about the roadmap `about` names or every roadmap, what this device keeps of each picture it sends, and the
// turn's mark. A question keeps gym's bounds.
export class OpenTurn {
  /**
   * @param {{ thread?: Id<CoachThreadValue> | null, about?: { treeId: string | null, stepId?: string | null } | null, question: string,
   *   pictures?: readonly CoachPicture[], kept?: Readonly<Record<string, Json>> }} input
   */
  constructor({ thread = null, about = null, question, pictures = [], kept = {} }) {
    precondition((thread === null) !== (about === null), 'a turn names its conversation, or what a new one is about');
    this.thread = thread;
    this.about = about;
    this.question = question;
    this.pictures = Object.freeze([...pictures]);
    // What this device keeps of each picture it sends, in the picture's device row (§9), by the picture's id.
    this.kept = Object.freeze({ ...kept });
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {import('../../../platform/domain-kit/acts.js').ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => ({
      thread: this.thread === null ? null : account.repository(CoachThread).find(this.thread, 'drawn'), replica: account.replica, moment: account.moment,
    }));
  }

  /** @param {ReturnType<OpenTurn['load']>} loaded @param {import('../../../platform/domain-kit/acts.js').ActIDSource} ids */
  decide({ thread, replica, moment }, ids) {
    if (this.thread !== null && thread === null) return gone(CoachThread.type, this.thread.record);
    const bytes = lengthIn('bytes', this.question);
    if (bytes > RoadmapLimits.questionBytes) {
      throw new Violation(RoadmapChecks.question, new Path('text'), { kind: 'tooLong', max: RoadmapLimits.questionBytes, unit: 'bytes', measured: bytes });
    }
    const blank = TextSpec.isBlank(this.question);
    if (blank && this.pictures.length === 0) throw new Violation(RoadmapChecks.question, new Path('text'), { kind: 'blank' });
    const plan = new Plan();
    const threadId = this.thread ?? ids.mint(CoachThread);
    if (this.about !== null) {
      plan.create(new Valid(new CoachThreadValue(threadId, { treeId: this.about.treeId, stepId: this.about.stepId ?? null, title: blank ? 'Photo' : this.question }),
        moment));
    }
    /** @type {Turn} */
    const turn = { thread: threadId, person: ids.mint(CoachMessage), coach: ids.mint(CoachMessage) };
    const at = moment.now;
    plan.create(new Valid(new CoachMessageValue({ id: turn.person, threadId, role: 'person', text: this.question, pictures: this.pictures, at }), moment));
    plan.create(new Valid(new CoachMessageValue({ id: turn.coach, threadId, role: 'coach', replica, at }), moment));
    for (const picture of this.pictures) {
      if (picture.localOnly && Object.hasOwn(this.kept, picture.id)) plan.device(CoachPicture.rowKey(picture.id), this.kept[picture.id] ?? null);
    }
    plan.device(TurnMark.key(turn.coach), TurnMark.opening);
    return writeIn(RoadmapScopes.account, plan, { thread: threadId.record, person: turn.person.record, coach: turn.coach.record });
  }
}

// §8 and §9: Coach's message takes its terminal state, its whole text, `truncated`, the code a turn that could not
// answer ended with, and, where the turn kept them, the facts of its calls and receipts (`turnRecords.js`), in one write
// that lets go of the turn's mark. A turn its writer already ended is final.
export class EndTurn {
  /**
   * @param {Id<CoachMessageValue>} message
   * @param {{ state: MessageState, text?: string | null, truncated?: boolean, refusal?: string | null, calls?: readonly Json[] | null,
   *   receipts?: readonly Json[] | null }} end
   */
  constructor(message, { state, text = null, truncated = false, refusal = null, calls = null, receipts = null }) {
    precondition(MessageStates.isTerminal(state), 'a turn ends in a terminal state');
    this.message = message;
    this.state = state;
    this.text = text;
    this.truncated = truncated;
    this.refusal = refusal;
    this.calls = calls === null ? null : Object.freeze([...calls]);
    this.receipts = receipts === null ? null : Object.freeze([...receipts]);
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {import('../../../platform/domain-kit/acts.js').ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => ({
      message: account.repository(CoachMessage).find(this.message, 'drawn'), marked: account.device(TurnMark.key(this.message)) !== null, moment: account.moment,
    }));
  }

  /** @param {ReturnType<EndTurn['load']>} loaded */
  decide({ message, marked, moment }) {
    if (message === null || !message.isCoach) return gone(CoachMessage.type, this.message.record);
    if (MessageStates.isWritersTerminal(message.state)) return ActDecision.unchanged(null);
    const kept = { ...(this.calls === null ? {} : { calls: this.calls }), ...(this.receipts === null ? {} : { receipts: this.receipts }) };
    const written = ['state', 'text', 'truncated', 'refusal', ...Object.keys(kept)];
    const plan = new Plan();
    plan.update(new Valid(message.with({ state: this.state, text: this.text ?? message.text, truncated: this.truncated, refusal: this.refusal, ...kept }),
      moment, written), { fields: written });
    if (marked) plan.device(TurnMark.key(this.message), null);
    return writeIn(RoadmapScopes.account, plan, null);
  }
}

// A turn whose own end the record refused ends `failed` all the same: its state alone, which no rule refuses, in the write
// that lets go of the turn's mark, so no turn stays running because a write of its own was refused. A turn its writer
// already ended is final.
export class FailTurn {
  /** @param {Id<CoachMessageValue>} message */
  constructor(message) {
    this.message = message;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {import('../../../platform/domain-kit/acts.js').ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => ({
      message: account.repository(CoachMessage).find(this.message, 'drawn'), marked: account.device(TurnMark.key(this.message)) !== null, moment: account.moment,
    }));
  }

  /** @param {ReturnType<FailTurn['load']>} loaded */
  decide({ message, marked, moment }) {
    if (message === null || !message.isCoach) return gone(CoachMessage.type, this.message.record);
    if (MessageStates.isWritersTerminal(message.state)) return ActDecision.unchanged(null);
    const plan = new Plan();
    plan.update(new Valid(message.with({ state: 'failed' }), moment, ['state']), { fields: ['state'] });
    if (marked) plan.device(TurnMark.key(this.message), null);
    return writeIn(RoadmapScopes.account, plan, null);
  }
}

// A turn refused before its answer began never happened: its two messages go, with the pictures they kept on this
// device, the conversation too when it held nothing else, and the turn's mark. It answers the picture ids forgotten.
export class WithdrawTurn {
  /** @param {Turn} turn */
  constructor(turn) {
    this.turn = turn;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {import('../../../platform/domain-kit/acts.js').ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => ({
      thread: account.repository(CoachThread).find(this.turn.thread, 'drawn'),
      messages: account.repository(CoachMessage).children(this.turn.thread, 'threadId', 'stored'),
      marked: account.device(TurnMark.key(this.turn.coach)) !== null,
    }));
  }

  /** @param {ReturnType<WithdrawTurn['load']>} loaded */
  decide({ thread, messages, marked }) {
    const withdrawn = messages.filter((message) => message.id.equals(this.turn.person) || message.id.equals(this.turn.coach));
    if (withdrawn.length === 0 && !marked) return ActDecision.unchanged(/** @type {string[]} */ ([]));
    const plan = new Plan();
    for (const message of withdrawn) plan.remove(message.id);
    const pictures = forgetPictures(plan, withdrawn);
    if (thread !== null && withdrawn.length === messages.length) plan.remove(this.turn.thread);
    if (marked) plan.device(TurnMark.key(this.turn.coach), null);
    return writeIn(RoadmapScopes.account, plan, pictures);
  }
}

// The rows of the pictures these messages kept on this device, forgotten in `plan`, at once even where the plan is held, as
// gym's are: an Undo brings the messages back, not the photos. It answers their ids.
/** @param {Plan} plan @param {readonly CoachMessageValue[]} messages @returns {string[]} */
export function forgetPictures(plan, messages) {
  const kept = messages.flatMap((message) => message.pictures).filter((picture) => picture.localOnly).map((picture) => picture.id);
  for (const id of kept) plan.device(CoachPicture.rowKey(id), null);
  return kept;
}

// The rows of pictures no message on this device names any more, forgotten: those of a conversation deleted on another
// device, whose messages left by a pull. A copy behind its log cannot tell a message gone from one not yet arrived, so it
// forgets none. Coach runs it as it starts. It answers their ids.
export class SweepPictures {
  constructor() {
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {import('../../../platform/domain-kit/acts.js').ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => {
      if (!account.caughtUpWithItsLog()) return { rows: [], named: new Set() };
      return {
        rows: Object.keys(account.devices(CoachPicture.rowKey(''))).sort(),
        named: new Set(account.repository(CoachMessage).all('stored').flatMap((message) => message.pictures.map((picture) => CoachPicture.rowKey(picture.id)))),
      };
    });
  }

  /** @param {ReturnType<SweepPictures['load']>} loaded */
  decide({ rows, named }) {
    const stray = rows.filter((key) => !named.has(key));
    if (stray.length === 0) return ActDecision.unchanged(/** @type {string[]} */ ([]));
    const plan = new Plan();
    for (const key of stray) plan.device(key, null);
    return writeIn(RoadmapScopes.account, plan, stray.map((key) => key.slice(CoachPicture.rowKey('').length)));
  }
}

// §7: a proposal minted, in one write of the person's records: its record, pending, about the roadmap it changes, from the
// conversation and Coach's message that made it; that message naming it; and every other proposal pending about the
// roadmap replaced, in id order, so the roadmap holds one pending proposal. The proposal comes under the id the tool host
// drew; one the device holds is taken. It answers the proposal's id.
export class MintProposal {
  /**
   * @param {{ proposal: Id<CoachProposalValue>, treeId: string, thread: Id<CoachThreadValue>, message: Id<CoachMessageValue>, changes: readonly Json[],
   *   base: readonly Json[] }} minted
   */
  constructor({ proposal, treeId, thread, message, changes, base }) {
    this.proposal = proposal;
    this.treeId = treeId;
    this.thread = thread;
    this.message = message;
    this.changes = Object.freeze([...changes]);
    this.base = Object.freeze([...base]);
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {import('../../../platform/domain-kit/acts.js').ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => {
      const proposals = account.repository(CoachProposal);
      return {
        message: account.repository(CoachMessage).find(this.message, 'drawn'),
        taken: proposals.record(this.proposal.record, 'stored') !== undefined || proposals.spentBorn(this.proposal) !== null,
        pending: proposals.all('drawn').filter((proposal) => proposal.treeId === this.treeId && proposal.state === 'pending'),
        moment: account.moment,
      };
    });
  }

  /** @param {ReturnType<MintProposal['load']>} loaded */
  decide({ message, taken, pending, moment }) {
    if (message === null || !message.isCoach || !message.threadId.equals(this.thread)) return gone(CoachMessage.type, this.message.record);
    if (taken) return ActDecision.refuse(RoadmapRefusals.ofRefused(new Refused('id-taken', this.proposal.ref, null, 'predicted')));
    const plan = new Plan();
    plan.create(new Valid(new CoachProposalValue(this.proposal, { treeId: this.treeId, threadId: this.thread, messageId: this.message, changes: this.changes,
      base: this.base }), moment));
    plan.update(new Valid(message.with({ proposalId: this.proposal }), moment, ['proposalId']), { fields: ['proposalId'] });
    for (const earlier of [...pending].sort((a, b) => Id.compare(a.id, b.id))) {
      plan.update(new Valid(earlier.with({ state: 'replaced' }), moment, ['state']), { fields: ['state'] });
    }
    return writeIn(RoadmapScopes.account, plan, this.proposal.record);
  }
}
