#!/usr/bin/env node
// A browser of the stack's account (room_stack.py) plants *Learn to sail* and begins two conversations about it through
// roadmap's domain on the browser's sync engine, so the phone signed in to the same account reads them by sync: a roadmap to
// ask about, a conversation begun in a browser, and one whose answer is a proposal the browser's domain minted, of a new step
// and a rewritten description. Run with `read-back` once the phone has applied it, a second browser reads the proposal applied
// and the new step on the roadmap by sync. It prints checks only, never an id, a question or an answer.
// Run: PORT=<the backend's port> WM_COACH_E2E_SESSION=<a file holding {account, token, email}> node tools/coach-e2e/room_seed.mjs [read-back]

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
import { CreateRoadmap, Roadmap } from '../../web/src/products/roadmap/domain/roadmaps.js';
import { RoadmapStep } from '../../web/src/products/roadmap/domain/steps.js';
import { CoachMessage, CoachProposal, CoachThread, EndTurn, MintProposal, OpenTurn } from '../../web/src/products/roadmap/domain/conversation.js';
import { readReached } from '../../web/src/products/roadmap/domain/abilities/standing.js';
import { ProposalAbilities } from '../../web/src/products/roadmap/domain/abilities/proposals.js';
import { RoadmapRefusals, RoadmapScopes } from '../../web/src/products/roadmap/domain/roadmapRules.js';
import { FakeLocks, FakeTimers } from '../../web/test/platform/sync/fakes.js';
import { signIn } from '../../web/test/platform/sync/signIn.js';

const PORT = Number(process.env.PORT);
const { account, token } = JSON.parse(readFileSync(process.env.WM_COACH_E2E_SESSION ?? '', 'utf8'));
setTimeout(() => { console.log('Deadline exceeded after 120 s'); process.exit(1); }, 120_000).unref();

const repo = fileURLToPath(new URL('../../', import.meta.url));
const { IDBFactory, IDBKeyRange } = createRequire(`${repo}web/package.json`)('fake-indexeddb');
const timers = new FakeTimers();
timers.time = Date.now();
const transport = new HttpTransport({ schema: registry.version, base: `http://127.0.0.1:${PORT}/roadmap`, timers: globalThis,
  reading: () => ({ wall: timers.time, mono: timers.time, boot: 'seed' }),
  scopedCommands: [...registry.commands.values()].filter((command) => command.scopedEffects).map((command) => command.name),
  socket: () => ({ readyState: 0, close() { this.readyState = 3; } }),
  fetch: (url, options) => fetch(url, { ...options, signal: AbortSignal.timeout(10_000), headers: { ...options.headers, Authorization: `Bearer ${token}` } }) });
const engine = await BrowserSyncEngine.open({ indexedDB: new IDBFactory(), keyRange: IDBKeyRange, storeName: new StoreName('seed'), registry, transport, timers,
  draw: (bound) => randomInt(bound), now: () => timers.time, monotonic: () => timers.time, navigator: { onLine: true, locks: new FakeLocks() },
  document: null, window: null, telemetry: { limit: 100, event() {}, failure() {} } });
await signIn(engine, account);
await engine.start();
engine.observe(RoadmapScopes.account);
const runner = new ActionRunner(new EngineReplica(engine), engine.registry, new FixedZone(0));
// An act run as the browser runs it, its gesture let go at once so the engine sends it.
const run = async (act) => {
  const outcome = await runner.runAct(act);
  if (outcome.kind === 'committed') await runner.release(outcome.receipt.gestureId);
  return outcome;
};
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

// What the browser's copy holds, read as an act that writes nothing.
const read = async (load) => {
  const outcome = await runner.runAct({ refusals: RoadmapRefusals, load, decide: (found) => ActDecision.unchanged(found) });
  if (outcome.kind !== 'unchanged') throw new Error('the browser could not read its copy');
  return outcome.result;
};

if (process.argv[2] === 'read-back') {
  await settle();
  await settle();
  const [sail] = await read((reader) => reader.inScope(RoadmapScopes.account, (account) => account.repository(Roadmap).all('drawn').map((roadmap) => String(roadmap.id.record))));
  const proposals = await read((reader) => reader.inScope(RoadmapScopes.account, (account) => account.repository(CoachProposal).all('drawn')
    .filter((proposal) => proposal.treeId === sail).map((proposal) => proposal.state)));
  console.log(`  ${proposals.length === 1 && proposals[0] === 'applied' ? 'ok  ' : 'FAIL'} the browser reads the proposal applied`);
  const labels = sail === undefined ? [] : await read((reader) => reader.inScope(RoadmapScopes.tree(sail), (tree) => tree.repository(RoadmapStep).all('drawn').map((step) => step.label)));
  const stepped = labels.includes('Sail with an instructor');
  console.log(`  ${stepped ? 'ok  ' : 'FAIL'} the browser reads the proposal's new step on the roadmap`);
  process.exit(proposals[0] === 'applied' && stepped ? 0 : 1);
}

const steps = [['choose', 'Choose a sailing course', []], ['parts', 'Name the boat parts', ['choose']], ['rig', 'Rig the boat', ['parts']],
  ['read', 'Read the wind', ['parts']], ['tie', 'Tie a bowline', ['parts']], ['leave', 'Leave the dock', ['rig', 'read']]];
const planted = await run(new CreateRoadmap('Learn to sail', {
  steps: steps.map(([key, label]) => ({ key, label })), links: steps.flatMap(([key, , follows]) => follows.map((from) => [from, key])) }));
console.log(`  ${planted.kind === 'committed' ? 'ok  ' : 'FAIL'} the browser planted Learn to sail`);
const opened = await run(new OpenTurn({ about: { treeId: String(planted.result.tree) }, question: 'Which step is first?' }));
const ended = opened.kind === 'committed'
  ? await run(new EndTurn(new Id(opened.result.coach, CoachMessage), { state: 'completed', text: 'Choose a sailing course comes first.' })) : opened;
console.log(`  ${ended.kind === 'committed' ? 'ok  ' : 'FAIL'} the browser began a conversation about it, its turn ended`);

// A second conversation, whose answer is a proposal the domain decides over the browser's copy and mints as the tool host's
// propose route does: *Sail with an instructor* after *Leave the dock*, and *Rig the boat*'s description rewritten.
const sail = String(planted.result.tree);
const standing = await read((reader) => readReached(reader, sail));
const ids = (type) => String((type === 'coachProposal' ? runner.mint(CoachProposal) : runner.mint(RoadmapStep, RoadmapScopes.tree(sail))).record);
const decided = ProposalAbilities.propose_roadmap_change(standing, { treeId: sail, changes: [
  { op: 'add_step', ref: 'new:instructor', label: 'Sail with an instructor', kind: 'build', prerequisites: [planted.result.steps.leave] },
  { op: 'describe', nodeId: planted.result.steps.rig, description: 'Step the mast, bend on the sails, then check every line before launch.' },
] }, sail, ids);
const asked = 'proposal' in decided ? await run(new OpenTurn({ about: { treeId: sail }, question: 'Plan a supervised sail' })) : { kind: 'refused' };
const minted = asked.kind === 'committed' ? await run(new MintProposal({ proposal: new Id(String(decided.result.proposalId), CoachProposal), treeId: sail,
  thread: new Id(asked.result.thread, CoachThread), message: new Id(asked.result.coach, CoachMessage), changes: decided.proposal.changes, base: decided.proposal.base })) : asked;
const proposed = minted.kind === 'committed'
  ? await run(new EndTurn(new Id(asked.result.coach, CoachMessage), { state: 'completed', text: 'Sail with an instructor first, once you can leave the dock.' })) : minted;
console.log(`  ${proposed.kind === 'committed' ? 'ok  ' : 'FAIL'} the browser's domain minted a proposal in a second conversation, its turn ended`);
await settle();
const left = engine.device.activeReplica.outbox.filter((entry) => ['ready', 'sent', 'held'].includes(entry.state)).length;
console.log(`  ${left === 0 ? 'ok  ' : 'FAIL'} the server took every write`);
process.exit(planted.kind === 'committed' && ended.kind === 'committed' && proposed.kind === 'committed' && left === 0 ? 0 : 1);
