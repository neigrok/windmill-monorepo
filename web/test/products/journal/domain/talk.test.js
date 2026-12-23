// @ts-check

// Talk's shared stories (packages/api-contract/journal/talk): a failure names its file and its step, never a word, a level or a callId (INV-4).

import assert from 'node:assert/strict';
import test from 'node:test';
import { jcs } from '../../../../../packages/api-contract/sync/reference/core/jcs.js';
import { JournalProduct } from '../../../../../packages/api-contract/sync/reference/journal/product.js';
import { utf8 } from '../../../../src/platform/sync/core/encoding.js';
import { JOURNAL_SCOPE, PageDocument } from '../../../../src/products/journal/domain/page.js';
import { refusalForm } from '../../../../src/products/journal/domain/journalRules.js';
import { PauseRule } from '../../../../src/products/journal/domain/take.js';
import { Talk } from '../../../../src/products/journal/domain/talk.js';
import { HeldPage, Passage, TalkMark } from '../../../../src/products/journal/domain/talkWriting.js';
import { SavePage } from '../../../../src/products/journal/domain/writing.js';
import { registry } from '../../../../src/products/journal/registry.js';
import { Harness } from '../../../platform/domain-kit/harness.js';
import { Contract, ContractError, momentOf } from '../../../platform/domain-kit/vectors.js';
import { corpus } from './journalCorpus.js';

/** @typedef {import('../../../../src/platform/domain-kit/values.js').Json} Json */
/** @typedef {import('../../../../src/platform/domain-kit/time.js').LocalDay} LocalDay */
/** @typedef {import('../../../../src/products/journal/domain/talk.js').TakeInput} TakeInput */
/** @typedef {import('../../../../src/products/journal/domain/talk.js').TakePhase} TakePhase */
/** @typedef {import('../../../../src/products/journal/domain/talk.js').TalkMessage} TalkMessage */
/** @typedef {import('../../../../src/products/journal/domain/talk.js').ResultAnswer} ResultAnswer */
/** @typedef {import('../../../../src/products/journal/domain/talkWriting.js').SaveSpoken} SaveSpoken */
/** @typedef {[number, number]} Span */

const OUTPUTS = ['phase', 'do', 'send', 'page', 'saved', 'mark', 'wakeAt'];
const TAKE_PHASES = new Set(['connecting', 'listening', 'bridging', 'ending', 'ended']);
const RECOVERY_PHASES = new Set(['recovering', 'recovered']);
const lossy = new TextDecoder('utf-8');

// The stories' list form: one value, or `[value, count]` for that value count times in a row.
/** @param {any} list @returns {number[]} */
function expand(list) {
  if (!Array.isArray(list)) throw new ContractError('a list is an array');
  return list.flatMap((item) => {
    if (!Array.isArray(item)) return [integer(item)];
    if (item.length !== 2) throw new ContractError('a run is [value, count]');
    return Array(integer(item[1])).fill(integer(item[0]));
  });
}

/** @param {any} value */
function integer(value) {
  if (!Number.isSafeInteger(value)) throw new ContractError('an integer');
  return /** @type {number} */ (value);
}

/** @param {any} value */
function text(value) {
  if (typeof value !== 'string') throw new ContractError('a string');
  return value;
}

/** @param {any} json @returns {TalkMessage} */
function message(json) {
  switch (json?.type) {
    case 'started': return { type: 'started' };
    case 'text': return { type: 'text', turn: integer(json.turn), delta: text(json.delta) };
    case 'turn': return { type: 'turn', turn: integer(json.turn), text: text(json.text) };
    case 'ended': return { type: 'ended', code: json.code === null ? null : text(json.code), text: text(json.text) };
    case 'failed': return { type: 'failed', code: text(json.code), text: text(json.text) };
    default: throw new ContractError('no live message of that type');
  }
}

/** @param {any} json @returns {ResultAnswer} */
function answer(json) {
  if (json.message !== undefined) return { kind: 'message', text: text(json.message.text) };
  if (json.unread !== undefined) return { kind: 'unread' };
  switch (json.code) {
    case 'conflict': return { kind: 'conflict' };
    case 'result_gone': return { kind: 'resultGone' };
    case 'call_unknown': return { kind: 'callUnknown' };
    default: throw new ContractError('no result code of that name');
  }
}

/** @param {any} json @returns {TakeInput} */
function input(json) {
  const [name, ...others] = Object.keys(json);
  if (name === undefined || others.length > 0) throw new ContractError('an input is an object of one key');
  const value = json[name];
  switch (name) {
    case 'press': case 'listen': case 'end': case 'undo': case 'background': case 'microphoneTaken': case 'captureFailed': case 'recover': case 'unsaved':
      return { kind: name };
    case 'checked':
      if (typeof value !== 'boolean') throw new ContractError('a check passed or not');
      return { kind: 'checked', passed: value };
    case 'clock': case 'zone': return { kind: 'clock' };
    case 'frames': return { kind: 'frames', energies: expand(value) };
    case 'heard': return { kind: 'heard', callId: text(value.callId), message: message(value.message) };
    case 'lost': return { kind: 'lost', callId: text(value.callId) };
    case 'unreadable': return { kind: 'unreadable', callId: text(value.callId) };
    case 'unopened': return { kind: 'unopened', callId: text(value.callId), code: text(value.code) };
    case 'result': return { kind: 'result', callId: text(value.callId), answer: answer(value) };
    default: throw new ContractError('no Talk input of that name');
  }
}

// A story's one page and its mark, as the reference's store holds them, read through the journal's reader and each save run as the journal's action.
class StoryStore {
  /** @param {number} offsetSeconds @param {Json} page @param {Json} mark */
  constructor(offsetSeconds, page, mark) {
    this.offsetSeconds = offsetSeconds;
    /** @type {any} */
    this.page = page;
    /** @type {any} */
    this.mark = mark;
  }

  // What the journal's reader reads at an instant: the story's page as the record of the day it asks for, and the mark.
  /** @param {number} at @param {LocalDay} day */
  scene(at, day) {
    const stamp = '1000:0:r_aaaaaaaaaaaa';
    const rows = this.page === null ? [] : [{ t: 'page', id: day.text, seq: 10,
      f: { mood: [null, stamp], energy: [null, stamp], source: [this.page.source, stamp] },
      x: { body: { text: this.page.body, rev: 1, merged: false } } }];
    const devices = this.mark === null ? {} : { [TalkMark.key]: this.mark };
    return { records: { drawn: rows }, now: at, offsetSeconds: this.offsetSeconds, devices };
  }

  // The page's text as the journal reads it: a page that holds no text is none.
  get text() {
    const body = this.page?.body;
    return typeof body === 'string' && Passage.holdsText(body) ? body : '';
  }

  /** @param {number} at */
  held(at) {
    const day = momentOf({ now: at, offsetSeconds: this.offsetSeconds }).today;
    return HeldPage.read(corpus.reader({ file: 'journal/talk/takes', name: 'the held page', input: this.scene(at, day), expect: null }, JOURNAL_SCOPE));
  }

  /** @param {SaveSpoken} save @param {number} at */
  run(save, at) {
    /** @type {any} */
    const form = corpus.decision(save, { file: 'journal/talk/takes', name: 'a save of the take', input: this.scene(at, save.day), expect: null },
      (result) => result, refusalForm);
    if (form.decision.unchanged !== undefined) return;
    const gesture = form.decision.write?.gesture;
    if (gesture === undefined) throw new ContractError('a save of the take was refused');
    // The stories' store takes a save's page whole; joining it to another hand's is the engine's, and its own corpus holds that.
    if (gesture.changes.some((/** @type {any} */ change) => change.t === 'page')) {
      const { body = '', source = 'typed' } = save.edit?.document ?? {};
      this.page = Passage.holdsText(body) ? { body, source } : null;
    }
    for (const { key, value } of gesture.local) {
      if (key !== TalkMark.key) throw new ContractError('a save of the take writes another device row');
      this.mark = value;
    }
  }
}

// What the runner knows of a take's passage from the store's side: its head, its sessions, the page it or its own recovery last landed, the mark read.
class PassageWitness {
  constructor() {
    /** @type {number | null} */
    this.bytesBefore = null;
    /** @type {Set<string>} */
    this.calls = new Set();
    this.own = '';
    this.ownBefore = '';
    // Whether a save of the take's own has written the page, and whether one had before the step.
    this.paged = false;
    this.pagedBefore = false;
    /** @type {any} */
    this.read = null;
    /** @type {{ text: string, mark: Json, written: string | null, byTake: boolean }[]} */
    this.leaves = [];
  }

  // The store's word on the step before: its saves up to the last that left the store as now held landed; a take with no page saved finds its head again.
  /** @param {StoryStore} store */
  unsaved(store) {
    let landed = this.leaves.length;
    while (landed > 0 && !(this.leaves[landed - 1]?.text === store.text && jcs(this.leaves[landed - 1]?.mark ?? null) === jcs(store.mark))) landed -= 1;
    const kept = this.leaves.slice(0, landed);
    this.own = kept.flatMap((leaf) => leaf.written === null ? [] : [leaf.written]).at(-1) ?? this.ownBefore;
    this.paged = kept.some((leaf) => leaf.byTake && leaf.written !== null) || this.pagedBefore;
    if (this.paged || this.bytesBefore === null) return;
    this.own = store.text;
    this.bytesBefore = utf8(new Passage(store.text).head).length;
  }

  begin() {
    this.ownBefore = this.own;
    this.pagedBefore = this.paged;
    this.leaves = [];
  }

  // A save as it left the store: a take's own is the one no guard holds, and a recovery's write is the take's own while its mark names only the take's sessions.
  /** @param {SaveSpoken} save @param {StoryStore} store */
  saved(save, store) {
    const byTake = save.whilePage === null;
    if (byTake && save.mark !== null) for (const session of save.mark.sessions) this.calls.add(session.callId);
    const own = byTake || save.mark !== null && save.mark.sessions.every((session) => this.calls.has(session.callId));
    const body = save.edit?.document.body ?? null;
    this.leaves.push({ text: store.text, mark: store.mark, written: own ? body : null, byTake });
    if (!own || body === null) return;
    this.own = body;
    if (byTake) this.paged = true;
  }

  // The step's end: a recovery reads by the mark the store last held.
  /** @param {StoryStore} store */
  stepped(store) {
    if (store.mark !== null) this.read = store.mark;
  }

  // A take a press opened finds the page as the step's saves left it, and the saves before its press were another take's.
  /** @param {number | null} bytesBefore @param {StoryStore} store */
  opened(bytesBefore, store) {
    this.bytesBefore = bytesBefore;
    this.calls = new Set(Array.isArray(store.mark?.sessions) ? store.mark.sessions.map((/** @type {any} */ session) => session.callId) : []);
    this.own = store.text;
    this.ownBefore = this.own;
    this.paged = false;
    this.pagedBefore = false;
    this.leaves = this.leaves.map((leaf) => ({ ...leaf, written: null, byTake: false }));
  }

  // The range after the head and its blank line, to the end; none over a page not the take's own, nor for a recovery but the take's own while Undo is offered.
  /** @param {string} shown @param {TakePhase | null} phase @param {StoryStore} store @param {boolean} offered @returns {Span | null} */
  passage(shown, phase, store, offered) {
    if (phase === null) return null;
    const own = shown === this.own;
    if (RECOVERY_PHASES.has(phase)) {
      /** @type {string[]} */
      const sessions = Array.isArray(this.read?.sessions) ? this.read.sessions.map((/** @type {any} */ session) => session.callId) : [];
      const head = this.read?.bytesBefore;
      if (!offered || !own || sessions.length === 0 || !sessions.every((callId) => this.calls.has(callId)) || !Number.isSafeInteger(head)) return null;
      return PassageWitness.range(shown, head);
    }
    if (this.bytesBefore === null || !TAKE_PHASES.has(phase)) return null;
    // An ended take shows a page; a running one shows its words, or the stored page once the page is full.
    if (phase === 'ended' ? !own : !own && shown === store.text) return null;
    return PassageWitness.range(shown, this.bytesBefore);
  }

  /** @param {string} shown @param {number} bytesBefore @returns {Span | null} */
  static range(shown, bytesBefore) {
    const bytes = utf8(shown);
    const opening = bytesBefore + (bytesBefore > 0 ? 2 : 0);
    if (bytes.length < opening) return null;
    if (bytesBefore > 0 && lossy.decode(bytes.subarray(bytesBefore, opening)) !== '\n\n') return null;
    if (!Passage.holdsText(lossy.decode(bytes.subarray(opening)))) return null;
    return [lossy.decode(bytes.subarray(0, opening)).length, shown.length];
  }
}

const orderForm = (/** @type {import('../../../../src/products/journal/domain/talk.js').TakeOrder} */ order) =>
  order.kind === 'microphone' ? { microphone: order.state } : { [order.kind]: order.callId };
const frameForm = (/** @type {import('../../../../src/products/journal/domain/talk.js').CallerFrame} */ frame) =>
  frame.kind === 'audio' ? { audio: [frame.first, frame.last] } : { type: frame.kind };

for (const vector of Contract.vectors('journal/talk/pauses.json')) {
  test(`journal/talk/pauses.json · ${vector.name}`, () => {
    const given = vector.input;
    if (given.op === 'PauseRule.energy') {
      const samples = expand(given.samples);
      assert.ok(samples.every((sample) => sample >= -32_768 && sample <= 32_767), 'a sample is 16 bits');
      return assert.equal(jcs({ energy: PauseRule.energy(Int16Array.from(samples)) }), jcs(vector.expect));
    }
    if (given.op !== 'PauseRule.commits') throw new ContractError('no Talk operation of that name');
    const rule = new PauseRule();
    const commits = expand(given.energies).flatMap((energy, index) => rule.commits(energy) ? [index + 1] : []);
    assert.equal(jcs({ commits }), jcs(vector.expect));
  });
}

// The README's runner: the page and the mark read as the app reads them, each save run in order as the journal's action, the outputs compared whole.
const stories = Contract.files('journal/talk/takes');
test('the stories folder holds stories', () => assert.ok(stories.length > 0));

for (const file of stories) {
  test(file, () => {
    /** @type {any} */
    const story = Contract.json(file);
    assert.deepEqual(Object.keys(story).sort(), ['end', 'format', 'given', 'name', 'recovered', 'steps'], `${file}: a story's keys`);
    assert.equal(story.format, 'journal-take/v1', `${file}: not a journal-take/v1 story`);
    assert.deepEqual(Object.keys(story.given).sort(), ['callIds', 'mark', 'offsetSeconds', 'page'], `${file}: given's keys`);
    const store = new StoryStore(integer(story.given.offsetSeconds), story.given.page, story.given.mark);
    /** @type {string[]} */
    const minted = [...story.given.callIds];
    let overdrawn = false;
    const mint = () => {
      const callId = minted.shift();
      if (callId !== undefined) return callId;
      overdrawn = true;
      return 'Z'.repeat(22);
    };
    const talk = new Talk();
    const witness = new PassageWitness();
    /** @type {Record<string, Json>} */
    let out = {};
    for (const [index, step] of story.steps.entries()) {
      const place = `${file} step ${index + 1}`;
      assert.deepEqual(Object.keys(step).sort(), ['at', 'in', 'out'], `${place}: a step's keys`);
      assert.deepEqual(Object.keys(step.out).sort(), [...OUTPUTS].sort(), `${place}: out's keys`);
      const at = integer(step.at);
      if (step.in.changed !== undefined) {
        store.page = step.in.changed;
        out = { ...out, do: [], send: [], saved: step.in.changed };
      } else {
        const given = input(step.in);
        const pressedBefore = talk.take?.pressedAt;
        // The device's zone: its offset is the one this step and every later step is given.
        if (step.in.zone !== undefined) store.offsetSeconds = integer(step.in.zone);
        if (step.in.unsaved !== undefined) {
          store.page = step.in.unsaved.page;
          store.mark = step.in.unsaved.mark;
          witness.unsaved(store);
        }
        const stepped = talk.step(given, at, store.offsetSeconds, store.held(at), mint);
        witness.begin();
        for (const save of stepped.saves) {
          store.run(save, at);
          witness.saved(save, store);
        }
        witness.stepped(store);
        out = { phase: stepped.phase, do: stepped.orders.map(orderForm), send: stepped.frames.map(frameForm),
          page: stepped.page === null ? null : { text: stepped.page.text, unsettled: stepped.page.unsettled.map(([from, to]) => [from, to]) },
          saved: store.page, mark: store.mark, wakeAt: stepped.wakeAt };
        // A press or a listen that began a take, and a quick open's check that opened its first door: the take finds the page as the step's saves left it.
        const firstDoor = stepped.orders.some((order) => order.kind === 'open') && store.mark?.sessions?.length === 1;
        const began = given.kind === 'press' || given.kind === 'listen' ? talk.take?.pressedAt !== pressedBefore : given.kind === 'checked' && firstDoor;
        if (began) witness.opened(firstDoor ? integer(store.mark?.bytesBefore) : null, store);
        const told = witness.passage(stepped.page?.text ?? '', stepped.phase, store, talk.offersUndo);
        assert.ok(jcs(stepped.page?.passage ?? null) === jcs(told), `${place}: the passage's range differs`);
      }
      const differing = OUTPUTS.filter((key) => jcs(out[key] ?? null) !== jcs(step.out[key]));
      assert.ok(differing.length === 0, `${place}: ${differing.join(', ')} differ`);
    }
    const end = talk.take?.takeEnd ?? null;
    assert.ok(jcs(end) === jcs(story.end), `${file}: end differs`);
    assert.ok(jcs(talk.recovery?.recovered ?? null) === jcs(story.recovered), `${file}: recovered differs`);
    assert.ok(minted.length === 0 && !overdrawn, `${file}: the take mints every callId given, and no more`);
  });
}

const nobody = new HeldPage(null, null);
const A = 'AAAAAAAAAAAAAAAAAAAAAA';
const B = 'BBBBBBBBBBBBBBBBBBBBBB';

// What the driver reads of a take for its events and its last minute.
test('a take says when its microphone closed for good', () => {
  const minted = [A, B];
  const talk = new Talk();
  /** @type {[TakeInput, number][]} */
  const steps = [[{ kind: 'press' }, 1_790_856_000_000], [{ kind: 'heard', callId: A, message: { type: 'started' } }, 1_790_856_000_400],
    [{ kind: 'lost', callId: A }, 1_790_856_001_000], [{ kind: 'heard', callId: B, message: { type: 'started' } }, 1_790_856_001_500],
    [{ kind: 'end' }, 1_790_856_002_000], [{ kind: 'heard', callId: B, message: { type: 'ended', code: null, text: '' } }, 1_790_856_002_600]];
  const closed = steps.map(([given, at]) => {
    talk.step(given, at, 0, nobody, () => minted.shift() ?? '');
    return talk.take?.microphoneClosedAt ?? null;
  });
  assert.deepEqual(closed, [null, null, null, null, 1_790_856_002_000, 1_790_856_002_000]);
  assert.equal(talk.take?.pressedAt, 1_790_856_000_000);
  const unopened = new Talk();
  unopened.step({ kind: 'press' }, 1_790_856_000_000, 0, nobody, () => A);
  unopened.step({ kind: 'end' }, 1_790_856_000_200, 0, nobody, () => '');
  assert.deepEqual([unopened.take?.phase, unopened.take?.microphoneClosedAt], ['ended', null]);
});

test('a take says the instant it must end by, as each step works out its day', () => {
  const noon = new Talk();
  noon.step({ kind: 'press' }, 1_790_856_000_000, 0, nobody, () => A);
  const late = new Talk();
  late.step({ kind: 'press' }, 1_790_906_100_000, -7_200, nobody, () => A);
  assert.equal(noon.take?.mustEndBy, 1_790_856_600_000);
  assert.equal(late.take?.mustEndBy, 1_790_906_380_000);
  // Five minutes further west, midnight is five minutes later.
  late.step({ kind: 'clock' }, 1_790_906_101_000, -7_500, nobody, () => '');
  assert.equal(late.take?.mustEndBy, 1_790_906_680_000);
});

// The store's word on the step before is read before the day: an Undo whose save did not land is offered again before midnight, and not after it.
test('an Undo not saved is not offered again once its day has gone', () => {
  const midnight = 1_790_899_200_000;
  const offeredAfterTold = (/** @type {number} */ told) => {
    const store = new StoryStore(0, { body: 'Up early.\n', source: 'typed' }, null);
    const talk = new Talk();
    const step = (/** @type {TakeInput} */ given, /** @type {number} */ at) => {
      for (const save of talk.step(given, at, 0, store.held(at), () => A).saves) store.run(save, at);
    };
    step({ kind: 'press' }, midnight - 60_000);
    step({ kind: 'heard', callId: A, message: { type: 'started' } }, midnight - 59_600);
    step({ kind: 'heard', callId: A, message: { type: 'turn', turn: 1, text: 'Walked.' } }, midnight - 59_000);
    step({ kind: 'end' }, midnight - 58_500);
    step({ kind: 'heard', callId: A, message: { type: 'ended', code: null, text: 'Walked.' } }, midnight - 58_200);
    const [page, mark] = [store.page, store.mark];
    step({ kind: 'undo' }, midnight - 1_000);
    [store.page, store.mark] = [page, mark];
    step({ kind: 'unsaved' }, told);
    return talk.offersUndo;
  };
  assert.deepEqual([offeredAfterTold(midnight - 500), offeredAfterTold(midnight + 1_000)], [true, false]);
});

// The account's page arrives between the press and the first settled turn. The take goes on from the page it found, an empty one,
// told in between that a step's save was lost after its page was written, and the account joins its words to its own.
test('words spoken on a day not read yet join the page the account holds, once', async () => {
  const account = await Harness.open({ registry, product: new JournalProduct(), scope: JOURNAL_SCOPE, start: 1_790_856_000_000 });
  await account.sync();
  const here = await account.device();
  try {
    await account.runner.run(new SavePage({ day: account.runner.moment().today, document: new PageDocument({ body: 'Account words.', mood: 7 }), typedOver: new PageDocument() }));
    const talk = new Talk();
    const step = async (/** @type {TakeInput} */ given) => {
      await here.advance(100);
      const saves = talk.step(given, here.runner.moment().now.ms, 0, here.runner.read(JOURNAL_SCOPE, HeldPage.read), () => A).saves;
      for (const save of saves) assert.equal((await here.runner.run(save)).kind, 'committed');
      return here.runner.read(JOURNAL_SCOPE, HeldPage.read).page?.fields() ?? null;
    };
    const heard = (/** @type {TalkMessage} */ said) => step({ kind: 'heard', callId: A, message: said });

    const pressed = await step({ kind: 'press' });
    await heard({ type: 'started' });
    await account.sync();
    const saved = [await heard({ type: 'turn', turn: 1, text: 'Walked.' }), await step({ kind: 'unsaved' }), await heard({ type: 'turn', turn: 2, text: 'Then soup.' })];
    await step({ kind: 'end' });
    saved.push(await heard({ type: 'ended', code: null, text: 'Walked. Then soup.' }));
    await account.sync();

    const joined = { body: 'Account words.\n\nWalked. Then soup.', mood: 7, energy: null, source: 'spoken' };
    assert.equal(pressed, null);
    assert.deepEqual(saved.map((held) => held?.body), ['Walked.', 'Walked.', 'Walked. Then soup.', 'Walked. Then soup.']);
    for (const phone of [here, account]) assert.deepEqual(phone.runner.read(JOURNAL_SCOPE, HeldPage.read).page?.fields(), joined);
  } finally { account.close(); here.close(); }
});

test('a mark that is no mark is refused without quoting it', () => {
  assert.throws(() => TalkMark.fromJSON({ day: '2026-10-01', bytesBefore: -1, pageDigest: 'x', sessions: [] }), { message: 'the device row talkTake is not a mark' });
  assert.throws(() => TalkMark.fromJSON({ day: '2026-10-01', bytesBefore: 1, pageDigest: 'x', sessions: [{ callId: A }] }), { message: 'the device row talkTake is not a mark' });
});
