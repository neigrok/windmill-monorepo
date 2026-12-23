// One page on three devices, typed on and deleted apart. Every word is typed once, so the page's end is known: the
// words that no device took out after it saw them. FUZZ_N runs (default 60) from FUZZ_SEED (default 1), each
// FUZZ_STEPS steps (default 160).

import assert from 'node:assert/strict';
import test from 'node:test';
import { steadyTiming } from '../../core/clock.js';
import { commit } from '../../client/commit.js';
import { onPullResponse, pullRequest } from '../../client/puller.js';
import { Device, Replica } from '../../client/replica.js';
import { nextPush, onPushResponse } from '../../client/sender.js';
import { drawn } from '../../client/views.js';
import { pull } from '../../server/pull.js';
import { push } from '../../server/push.js';
import { ServerState } from '../../server/state.js';
import { Rng } from '../../vectors/fixtures.js';
import { journalProduct as product, journalRegistry as registry, journalState } from '../../vectors/journal.js';

const runs = Number(process.env.FUZZ_N ?? 60);
const steps = Number(process.env.FUZZ_STEPS ?? 160);
const firstSeed = Number(process.env.FUZZ_SEED ?? 1);

const SCOPE = 'self/journal';
const DAY = '2026-10-01';
const wordsIn = (text) => text.split(/\s+/u).filter((word) => word !== '');

// One device: its replica, and an editor holding `text` typed over `from`, the page it took or last saved.
class Phone {
  constructor(world, name) {
    const id = `rp_${name.repeat(32)}`;
    this.world = world;
    this.replica = Replica.fresh({ replica: id, state: 'bound', account: 'A' });
    this.device = new Device({ active: id, replicas: [this.replica.toJSON()] });
    this.replica = this.device.activeReplica;
    this.actor = `r_${name.repeat(12)}`;
    this.gestures = 0;
    this.openPage();
  }

  get ctx() {
    return { registry, actor: this.actor, deviceNow: this.world.now, ended: [], telemetry: [], events: [], appVersion: '1', device: this.device,
      nextGestureId: () => `g${this.actor}${(this.gestures += 1)}`, newReplicaId: () => assert.fail('no re-identify') };
  }

  shown() {
    return drawn(this.replica, registry, SCOPE).get(JSON.stringify(['page', DAY]))?.x?.body ?? '';
  }

  openPage() {
    this.from = this.shown();
    this.text = this.from;
  }

  save(text, rated) {
    commit(this.replica, this.ctx, SCOPE, [{ op: 'write', t: 'page', id: DAY, x: { body: { text, from: this.from } }, ...(rated ? { f: rated } : {}) }]);
    this.from = text;
    this.text = text;
  }

  push({ replyLost = false, budget } = {}) {
    const request = nextPush(this.replica, this.ctx);
    if (!request) return false;
    const pushed = push({ state: this.world.server, registry, product, account: 'A', request, serverNow: this.world.now, budget });
    this.world.server = pushed.state;
    if (!replyLost) onPushResponse(this.replica, this.ctx, request, pushed.response, steadyTiming(this.world.now, this.world.now));
    return true;
  }

  pull() {
    const request = pullRequest(this.replica, registry, [SCOPE]);
    const pulled = pull({ state: this.world.server, registry, product, account: 'A', request, serverNow: this.world.now });
    onPullResponse(this.replica, this.ctx, request, pulled.response, steadyTiming(this.world.now, this.world.now));
  }
}

class World {
  constructor(seed) {
    this.rng = new Rng(seed);
    this.now = 1000;
    this.server = new ServerState(journalState());
    this.phones = ['a', 'b', 'c'].map((name) => new Phone(this, name));
    this.typed = new Set();
    this.takenOut = new Set();
    this.seen = { deletes: 0, blankPages: 0, repliesLost: 0, merges: 0 };
  }

  newWords() {
    return Array.from({ length: 1 + this.rng.int(3) }, () => {
      const word = `w${this.typed.size}`;
      this.typed.add(word);
      return word;
    });
  }

  takeOut(words) {
    for (const word of words) this.takenOut.add(word);
  }

  type(phone) {
    const words = wordsIn(phone.text);
    const at = this.rng.int(words.length + 1);
    const over = this.rng.chance(0.4) ? this.rng.int(4) : 0;
    this.takeOut(words.slice(at, at + over));
    const put = this.rng.chance(0.75) ? this.newWords() : [];
    phone.save([...words.slice(0, at), ...put, ...words.slice(at + over)].join(this.rng.pick([' ', '\n'])));
  }

  step() {
    this.now += 10;
    const phone = this.rng.pick(this.phones);
    const roll = this.rng.int(20);
    if (roll < 9) this.type(phone);
    else if (roll < 10) {
      phone.openPage();
      this.takeOut(wordsIn(phone.text));
      phone.save('', { mood: null, energy: null, source: 'typed' });
      this.seen.deletes += 1;
    } else if (roll < 12) phone.openPage();
    else if (roll < 16) {
      const replyLost = this.rng.chance(0.2);
      const budget = this.rng.chance(0.3) ? 1 + this.rng.int(3) : undefined;
      if (phone.push({ replyLost, budget }) && replyLost) this.seen.repliesLost += 1;
    } else phone.pull();

    const body = this.server.row('acct:A/journal', 'page', DAY)?.x?.body;
    const kept = this.server.toJSON().revisions?.['acct:A/journal'] ?? [];
    assert.ok(kept.length <= 10);
    if (body?.merged) this.seen.merges += 1;
    if (body && body.text.trim() === '') {
      this.seen.blankPages += 1;
      assert.deepEqual(kept, []);
    }
  }

  settle() {
    for (let round = 0; round < 3; round += 1) {
      for (const phone of this.phones) {
        this.now += 10;
        while (phone.push());
        phone.pull();
      }
    }
  }
}

test(`a page typed on by three devices: ${runs} runs of ${steps} steps from seed ${firstSeed}`, () => {
  const totals = { deletes: 0, blankPages: 0, repliesLost: 0, merges: 0 };
  for (let seed = firstSeed; seed < firstSeed + runs; seed += 1) {
    const world = new World(seed);
    for (let k = 0; k < steps; k += 1) world.step();
    world.settle();

    const { text } = world.server.row('acct:A/journal', 'page', DAY).x.body;
    const standing = [...world.typed].filter((word) => !world.takenOut.has(word));
    assert.deepEqual(wordsIn(text).sort(), standing.sort(), `seed ${seed}`);
    assert.deepEqual(world.phones.map((phone) => phone.shown()), [text, text, text], `seed ${seed}`);
    for (const event of Object.keys(totals)) totals[event] += world.seen[event];
  }
  if (runs >= 60 && steps >= 160) for (const [event, count] of Object.entries(totals)) assert.ok(count > 0, `no run produced: ${event}`);
});
