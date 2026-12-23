#!/usr/bin/env node
// A browser of one account on the drive's stack (drive_stack.py): the web's sync engine and roadmap's domain in Node, as
// tools/coach-e2e/room_seed.mjs runs them, signed in with the session the stack minted. Each run is a fresh browser: it
// reads the account by sync, runs one command, closes as a tab does, letting a held delete go, and waits until the server
// has taken every write, then prints one JSON line of what the command made or read with the count of writes left unsent.
// Steps are named by their labels, which a fixture keeps unique within a roadmap.
//   plant {title, done?, public?}         *Learn to sail*'s six steps under `title`, the `done` ones completed, made public
//   edit {tree, ops}                      each op one act: {complete}, {rename, to}, {delete} or {add, after}
//   delete-roadmap {tree}
//   read {}                               every roadmap of the account with its steps, and Coach's conversations
// Run: PORT=<the backend's port> WM_ROADMAP_E2E_SESSION=<a file holding {account, token, email}> \
//   node tools/roadmap-e2e/browser.mjs <command> '<arguments as JSON>'

import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
import { randomInt } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { BrowserSyncEngine } from '../../web/src/platform/sync/engine.js';
import { StoreName } from '../../web/src/platform/sync/store.js';
import { HttpTransport } from '../../web/src/platform/sync/transport.js';
import { ActionRunner, EngineReplica } from '../../web/src/platform/domain-kit/runner.js';
import { FixedZone } from '../../web/src/platform/domain-kit/time.js';
import { Id } from '../../web/src/platform/domain-kit/entities.js';
import { ActDecision } from '../../web/src/platform/domain-kit/acts.js';
import { registry } from '../../web/src/products/roadmap/registry.js';
import { CreateRoadmap, DeleteRoadmap, Roadmap, RoadmapMeta, SetVisibility } from '../../web/src/products/roadmap/domain/roadmaps.js';
import { ChangeStep, CreateStep, DeleteStep, RoadmapStep, readTree } from '../../web/src/products/roadmap/domain/steps.js';
import { FollowGraph } from '../../web/src/products/roadmap/domain/graph.js';
import { Complete, StepMark } from '../../web/src/products/roadmap/domain/progress.js';
import { Subtask } from '../../web/src/products/roadmap/domain/workspace.js';
import { CoachMessage, CoachProposal, CoachThread } from '../../web/src/products/roadmap/domain/conversation.js';
import { RoadmapRefusals, RoadmapScopes } from '../../web/src/products/roadmap/domain/roadmapRules.js';
import { FakeLocks, FakeTimers } from '../../web/test/platform/sync/fakes.js';
import { signIn } from '../../web/test/platform/sync/signIn.js';

const [command, given = '{}'] = process.argv.slice(2);
const asked = JSON.parse(given);
const PORT = Number(process.env.PORT);
const { account, token } = JSON.parse(readFileSync(process.env.WM_ROADMAP_E2E_SESSION ?? '', 'utf8'));
setTimeout(() => { console.log(JSON.stringify({ error: 'deadline' })); process.exit(1); }, 120_000).unref();

const repo = fileURLToPath(new URL('../../', import.meta.url));
const { IDBFactory, IDBKeyRange } = createRequire(`${repo}web/package.json`)('fake-indexeddb');
const timers = new FakeTimers();
timers.time = Date.now();
const transport = new HttpTransport({ schema: registry.version, base: `http://127.0.0.1:${PORT}/roadmap`, timers: globalThis,
  reading: () => ({ wall: timers.time, mono: timers.time, boot: 'browser' }),
  scopedCommands: [...registry.commands.values()].filter((known) => known.scopedEffects).map((known) => known.name),
  socket: () => ({ readyState: 0, close() { this.readyState = 3; } }),
  fetch: (url, options) => fetch(url, { ...options, signal: AbortSignal.timeout(10_000), headers: { ...options.headers, Authorization: `Bearer ${token}` } }) });
const engine = await BrowserSyncEngine.open({ indexedDB: new IDBFactory(), keyRange: IDBKeyRange, storeName: new StoreName('browser'), registry, transport, timers,
  draw: (bound) => randomInt(bound), now: () => timers.time, monotonic: () => timers.time, navigator: { onLine: true, locks: new FakeLocks() },
  document: null, window: null, telemetry: { limit: 100, event() {}, failure() {} } });
await signIn(engine, account);
await engine.start();
engine.observe(RoadmapScopes.account);
const runner = new ActionRunner(new EngineReplica(engine), engine.registry, new FixedZone(0));

// Sends what the browser wrote and pulls what the server holds, until neither has more to do.
const settle = async () => {
  for (let turn = 0; turn < 40; turn++) {
    for (let wait = 0; !engine.leader && wait < 1000; wait++) await new Promise((done) => setImmediate(done));
    timers.time = Math.max(timers.time + 1, Date.now());
    engine.kick();
    await engine.send();
    engine.kickPull();
    await engine.pull();
  }
};

// An act run as the browser runs it and its tab then closed: a held delete goes as the closing tab lets it go, at once.
const run = async (act) => {
  const outcome = await runner.runAct(act);
  if (outcome.kind === 'committed') await engine.leave();
  return outcome;
};

// What the browser's copy holds, read as an act that writes nothing.
const read = async (load) => {
  const outcome = await runner.runAct({ refusals: RoadmapRefusals, load, decide: (found) => ActDecision.unchanged(found) });
  if (outcome.kind !== 'unchanged') throw new Error('the browser could not read its copy');
  return outcome.result;
};

const roadmapsOf = () => read((reader) => reader.inScope(RoadmapScopes.account,
  (scope) => scope.repository(Roadmap).all('drawn').map((roadmap) => String(roadmap.id.record))));

// One roadmap as the account holds it: its title and visibility, and each step by its label, whether it is done, the
// labels of the steps it follows as the web draws them, past a deleted step to the ones behind it, and of its subtasks.
const roadmap = async (tree) => {
  const { meta, drawn } = await read((reader) => reader.inScope(RoadmapScopes.tree(tree), (scope) => ({
    meta: scope.repository(RoadmapMeta).find(new Id('meta', RoadmapMeta), 'drawn'),
    drawn: readTree(tree, scope),
  })));
  const { marks, subtasks } = await read((reader) => reader.inScope(RoadmapScopes.overlay(tree), (scope) => ({
    marks: scope.repository(StepMark).all('drawn'),
    subtasks: scope.repository(Subtask).all('drawn'),
  })));
  const graph = new FollowGraph(drawn);
  const steps = drawn.nodes.filter((step) => step.present);
  const label = new Map(steps.map((step) => [step.id, step.label]));
  const done = new Set(marks.filter((mark) => mark.status === 'complete').map((mark) => String(mark.id.record)));
  return { tree, title: meta?.title ?? '', visibility: meta?.visibility ?? 'private', steps: steps.map((step) => ({
    label: step.label, done: done.has(step.id), follows: graph.followed(step.id).map((followed) => label.get(followed.id)),
    subtasks: subtasks.filter((subtask) => subtask.step === step.id).map((subtask) => subtask.label),
  })) };
};

const stepsOf = async (tree) => new Map((await read((reader) => reader.inScope(RoadmapScopes.tree(tree),
  (scope) => scope.repository(RoadmapStep).all('drawn')))).map((step) => [step.label, String(step.id.record)]));

const sail = [['Choose a sailing course', []], ['Name the boat parts', ['Choose a sailing course']], ['Rig the boat', ['Name the boat parts']],
  ['Read the wind', ['Name the boat parts']], ['Tie a bowline', ['Name the boat parts']], ['Leave the dock', ['Rig the boat', 'Read the wind']]];

const commands = {
  async plant({ title, done = [], public: open = false }) {
    const planted = await run(new CreateRoadmap(title, { steps: sail.map(([label]) => ({ key: label, label })),
      links: sail.flatMap(([label, follows]) => follows.map((from) => [from, label])) }));
    if (planted.kind !== 'committed') return { refused: planted.kind };
    const tree = String(planted.result.tree);
    for (const label of done) await run(Complete(tree, planted.result.steps[label]));
    if (open) await run(new SetVisibility(tree, 'public'));
    return { tree, steps: Object.fromEntries(Object.entries(planted.result.steps).map(([label, id]) => [label, String(id)])) };
  },

  async edit({ tree, ops }) {
    const refused = [];
    for (const op of ops) {
      const steps = await stepsOf(tree);
      const act = 'complete' in op ? Complete(tree, steps.get(op.complete))
        : 'rename' in op ? new ChangeStep(tree, steps.get(op.rename), { label: op.to })
          : 'delete' in op ? new DeleteStep(tree, steps.get(op.delete))
            : new CreateStep(tree, { label: op.add }, [steps.get(op.after)]);
      const outcome = await run(act);
      if (outcome.kind !== 'committed') refused.push(outcome.kind);
    }
    return { refused };
  },

  async 'delete-roadmap'({ tree }) {
    const outcome = await run(new DeleteRoadmap(tree));
    return { refused: outcome.kind === 'committed' ? [] : [outcome.kind] };
  },

  async read() {
    const roadmaps = [];
    for (const tree of await roadmapsOf()) roadmaps.push(await roadmap(tree));
    const { threads, messages, proposals } = await read((reader) => reader.inScope(RoadmapScopes.account, (scope) => ({
      threads: scope.repository(CoachThread).all('drawn'),
      messages: scope.repository(CoachMessage).all('drawn'),
      proposals: scope.repository(CoachProposal).all('drawn'),
    })));
    return { roadmaps, threads: threads.map((thread) => ({ title: thread.title,
      messages: messages.filter((message) => String(message.threadId.record) === String(thread.id.record)).length })),
    proposals: proposals.map((proposal) => proposal.state) };
  },
};

if (!(command in commands)) {
  console.log(JSON.stringify({ error: 'unknown command' }));
  process.exit(2);
}
await settle();
const answer = await commands[command](asked);
await settle();
const left = engine.device.activeReplica.outbox.filter((entry) => ['ready', 'sent', 'held'].includes(entry.state)).length;
console.log(JSON.stringify({ ...answer, unsent: left }));
process.exit(left === 0 ? 0 : 1);
