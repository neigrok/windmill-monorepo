// The rig of the page Coach's tests: a real browser engine against roadmap's reference server with a roadmap on it, the
// room as it hands itself to Coach, the page's Coach over a played AI service, and Web Locks played faithfully, an
// exclusive lock a name, asked with or without waiting, let go of when the tab that holds it dies. Not a test file.

import assert from 'node:assert/strict';
import { register } from 'node:module';

register('../../../jsxLoader.mjs', import.meta.url);

const { RoadmapProduct } = await import('../../../../../packages/api-contract/sync/reference/roadmap/product.js');
const { RoadmapProfile } = await import('../../../../src/products/roadmap/coach/profile.js');
const { RoadmapCoach } = await import('../../../../src/products/roadmap/coach/roadmapCoach.js');
const { RoadmapTurnTelemetry } = await import('../../../../src/products/roadmap/coach/turnTelemetry.js');
const { CoachMessage } = await import('../../../../src/products/roadmap/domain/conversation.js');
const { StepMark } = await import('../../../../src/products/roadmap/domain/progress.js');
const { CreateRoadmap } = await import('../../../../src/products/roadmap/domain/roadmaps.js');
const { RoadmapScopes } = await import('../../../../src/products/roadmap/domain/roadmapRules.js');
const { ReplicaReading } = await import('../../../../src/products/roadmap/room/ReplicaReading.js');
const { Harness } = await import('../../../platform/domain-kit/harness.js');
const { roadmapRegistry } = await import('../domain/vectors.js');

const quietTimers = { setInterval: () => null, clearInterval() {}, setTimeout, clearTimeout };
export const committed = (outcome) => {
  assert.equal(outcome.kind, 'committed', JSON.stringify(outcome));
  return outcome.result;
};

// The person's roadmap, synced: `dock` and `knot` lead to `sail`.
export async function sailing(t, options = {}) {
  const a = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account, ...options });
  t.after(() => a.close());
  const { tree, steps } = committed(await a.runner.runAct(new CreateRoadmap('Learn to sail', { steps: [
    { key: 'dock', label: 'Leave the dock' }, { key: 'knot', label: 'Tie a bowline' }, { key: 'sail', label: 'Sail with an instructor' },
  ], links: [['dock', 'sail'], ['knot', 'sail']] })));
  for (const scope of [RoadmapScopes.tree(tree), RoadmapScopes.overlay(tree)]) a.observe(scope);
  if (!options.anonymous) await a.sync();
  return { a, tree, steps };
}

// The room open on the device's copy of `treeId`, as it hands itself to Coach: its reading, its session, its Activity.
export async function openRoom(t, a, treeId, { owner = true } = {}) {
  const handles = { sessionRef: { current: null } };
  const snapshot = { engine: a.engine, ready: true, online: true, error: false, signedIn: true };
  const reading = new ReplicaReading({ treeId, room: handles, say() {}, timers: a.env.timers, session: { getSnapshot: () => snapshot, subscribe: () => () => {} },
    repository: { loadProgress: async () => assert.fail('an owner reads their own marks'), loadActivity: async () => [] } });
  assert.notEqual(await reading.read({ signal: new AbortController().signal }), null);
  reading.follow({ onTree() {}, onProgress() {}, onWorkspace() {}, onGuides() {}, onFiled() {}, onLanding() {}, onActivity() {} });
  t.after(() => reading.close());
  const rows = [];
  return { treeId, owner, reading, session: () => handles.sessionRef.current, held: () => [], marks: () => null, activity: (row, options) => rows.push([row, options]), rows };
}

// The page's Coach over the phone's engine, with what it tells and reports kept, Coach turned on. It holds the locks of a
// browser of its own unless `runtime` names a tab of one several pages share.
export function coachOver(a, ai, options = {}) {
  const told = { events: [], reports: [] };
  const profile = new RoadmapProfile();
  const track = (name, props) => told.events.push([name, props]);
  let coach = null;
  const telemetry = new RoadmapTurnTelemetry({ catalog: profile.catalog, outcomes: Object.keys(profile.words.refusals), truncated: () => coach.host.lastEnd?.truncated === true,
    event: track, capture: (...args) => told.reports.push(args) });
  coach = new RoadmapCoach({ engine: a.engine, ai, aiServices: { ask: async () => true, asksAt: () => null }, runtime: browserLocks().tab('page'), profile, telemetry,
    online: () => true, now: () => 0, textEvery: 0,
    timers: quietTimers, track, ...options });
  return { coach, told, profile };
}

export const settle = async (coach) => { while (coach.running) await coach.running.done; };
export const messageOf = (a, id) => a.drawn(CoachMessage).find((message) => message.id.equals(id));
export const called = (name, input, id = 'c1') => ({ toolCall: { id, name, input } });
export const done = (a, tree, step) => a.drawn(StepMark, RoadmapScopes.overlay(tree)).some((mark) => mark.id.record === step && mark.status === 'complete');
export const marks = (a) => a.runner.read(RoadmapScopes.account, (read) => Object.keys(read.devices('runningTurn:')));
export const labelOf = (a, tree, step) => a.runner.read(RoadmapScopes.tree(tree), (read) => read.views.visible('drawn', 'node').find((record) => record.id === step)?.f.label[0] ?? null);
export const wait = (ms = 5) => new Promise((resolve) => setTimeout(resolve, ms));
export const until = async (holds, what = 'the wait', rounds = 400) => {
  for (let round = 0; round < rounds; round += 1) { if (await holds()) return; await wait(); }
  assert.fail(`${what} never came`);
};

// Web Locks across the tabs of one browser: `tab(name)` is one tab's runtime, and `kill(name)` is that tab closing, which
// lets go of every lock it holds, as the browser does, and lets nothing it still awaits run under one.
export function browserLocks() {
  const held = new Map();
  const dead = new Set();
  let serial = 0;
  const release = (name, owner) => {
    const lock = held.get(name);
    if (!lock || lock.owner !== owner) return;
    const next = lock.waiting.shift();
    if (!next) { held.delete(name); return; }
    lock.owner = next.owner;
    next.grant();
  };
  const tab = (owner) => ({
    now: () => 0,
    newId: () => `call${String(++serial).padStart(18, '0')}`,
    withLock: async (name, { ifAvailable }, body) => {
      const lock = held.get(name);
      if (lock) {
        if (ifAvailable) return body(false);
        await new Promise((grant) => lock.waiting.push({ owner, grant }));
      } else held.set(name, { owner, waiting: [] });
      try { return await body(true); }
      finally { if (!dead.has(owner)) release(name, owner); }
    },
  });
  const kill = (owner) => {
    dead.add(owner);
    for (const [name, lock] of [...held]) if (lock.owner === owner) release(name, owner);
  };
  return { tab, kill, held: () => [...held].map(([name, lock]) => [name, lock.owner]) };
}
