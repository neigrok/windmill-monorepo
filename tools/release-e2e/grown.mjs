#!/usr/bin/env node
// Fills an account of a local stack with what an account of a year or so holds, through the web's own engine and domain as a
// browser writes it: thirty-six workouts of twenty sets over three months, or as many as WM_GROWN_WORKOUTS says, over a year at
// most, with their routines and a weigh-in a day; forty-five journal pages, five of them of 700 sentences and today's an
// ordinary one; and forty-two roadmaps in twelve trees up to three deep, about eight hundred steps with marks, pointers,
// notes, subtasks and links. Everything in it is invented.
// Run: WM_GROWN_ORIGIN=http://127.0.0.1:18600 WM_GROWN_EMAIL=… WM_GROWN_CODE=… node tools/release-e2e/grown.mjs

import { ProductBrowser } from '../local-stack/productBrowser.mjs';
import { roadmap } from '../local-stack/roadmapBrowser.mjs';
import { Draft } from '../../web/src/platform/domain-kit/drafts.js';
import { Id } from '../../web/src/platform/domain-kit/entities.js';
import { Instant, LocalDay } from '../../web/src/platform/domain-kit/time.js';
import { registry as gymRegistry } from '../../web/src/products/gym/registry.js';
import { WeighIn, WeighInValue, SaveWeighIn } from '../../web/src/products/gym/domain/bodyweight.js';
import { Exercise } from '../../web/src/products/gym/domain/catalogue.js';
import { GymRefusals } from '../../web/src/products/gym/domain/gymRules.js';
import { Routine, RoutineEntry, RoutineValue, SaveRoutine, SetTarget } from '../../web/src/products/gym/domain/routines.js';
import { Session, TrainingSet } from '../../web/src/products/gym/domain/training.js';
import { ImportedSet, ImportSession } from '../../web/src/products/gym/domain/trainingActions.js';
import { registry as journalRegistry } from '../../web/src/products/journal/registry.js';
import { JournalRefusals } from '../../web/src/products/journal/domain/journalRules.js';
import { JOURNAL_SCOPE, Page, PageDocument } from '../../web/src/products/journal/domain/page.js';
import { SavePage } from '../../web/src/products/journal/domain/writing.js';
import { Complete, SetPointer } from '../../web/src/products/roadmap/domain/progress.js';
import { CreateRoadmap, CreateSubtree, Roadmap } from '../../web/src/products/roadmap/domain/roadmaps.js';
import { ImportSteps } from '../../web/src/products/roadmap/domain/steps.js';
import { AddStepLink, AddSubtask } from '../../web/src/products/roadmap/domain/workspace.js';

const DAY = 86_400_000;
const { WM_GROWN_ORIGIN: origin, WM_GROWN_EMAIL: email, WM_GROWN_CODE: code } = process.env;
const workouts = Number(process.env.WM_GROWN_WORKOUTS ?? 36);
if (!origin || !email || !code) throw new Error('WM_GROWN_ORIGIN, WM_GROWN_EMAIL and WM_GROWN_CODE are required');

const now = Date.now();
const today = Math.floor(now / DAY);
const range = (count) => Array.from({ length: count }, (_, index) => index);

async function ask(method, path, body, token) {
  const reply = await fetch(origin + path, { method, signal: AbortSignal.timeout(20_000),
    headers: { 'Content-Type': 'application/json', ...(token ? { Authorization: `Bearer ${token}` } : {}) },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }) });
  const text = await reply.text();
  if (!reply.ok) throw new Error(`${method} ${path} answered ${reply.status}`);
  return text === '' ? null : JSON.parse(text);
}

async function write(browser, outcome) {
  const { kind, receipt, refusal, result } = await outcome;
  if (kind !== 'committed') throw new Error(`a write was ${kind}: ${JSON.stringify(refusal ?? null)}`);
  await browser.runner.release(receipt.gestureId);
  return result;
}

async function settled(browser, isDone) {
  for (const end = Date.now() + 180_000; Date.now() < end; await new Promise((done) => setTimeout(done, 100))) {
    await browser.settle();
    if (await isDone()) return;
  }
  throw new Error('the service did not take or give everything within three minutes');
}

async function openRoom(path, product, account, token) {
  const browser = await ProductBrowser.open({ service: origin + path, account, token, product });
  await settled(browser, () => browser.read((reader) => reader.inScope(product.scope, (scope) => scope.firstPullComplete())));
  return browser;
}

const SENTENCES = ['The big task went well today.', 'A small task is left for tomorrow.', 'Rain on the window all morning, — and tea ☕️.',
  'We walked to the river and back.', 'Nothing to say, and I said it anyway.', '- one\n- two\n- three', '«Далеко» is a long word for a short way.'];

async function fillJournal(account, token) {
  const browser = await openRoom('/journal', { registry: journalRegistry, scope: JOURNAL_SCOPE, refusals: JournalRefusals }, account, token);
  for (const index of range(45)) {
    const sentences = index % 9 === 4 ? 700 : 6 + (index % 20) * 4;
    const body = range(sentences).map((line) => SENTENCES[(index + line) % SENTENCES.length]).join(index % 2 ? ' ' : '\n\n');
    await write(browser, browser.runner.run(new SavePage({ day: LocalDay.civil(today - index * 2 - (index > 20 ? index : 0)),
      document: new PageDocument({ body }), typedOver: new PageDocument() })));
  }
  await settled(browser, () => browser.unsent === 0);
  console.log('  45 pages');
}

const MOVEMENTS = ['bench-press', 'barbell-row', 'overhead-press', 'lateral-raise', 'back-squat', 'romanian-deadlift', 'leg-press'];

async function fillGym(account, token) {
  const browser = await openRoom('/gym', { registry: gymRegistry, scope: Session.scope, refusals: GymRefusals }, account, token);
  const { runner } = browser;
  const routines = [];
  for (const position of range(4)) {
    const id = runner.mint(Routine);
    const moves = range(5).map((index) => MOVEMENTS[(position + index) % MOVEMENTS.length]);
    const lines = moves.map((exercise) => new RoutineEntry(new Id(exercise, Exercise), range(4).map(() => new SetTarget(8, 40)), 120));
    await write(browser, runner.run(SaveRoutine(Draft.new(new RoutineValue(id)).edit(() => new RoutineValue(id, `Routine ${position + 1}`, position, lines)))));
    routines.push({ id, moves });
  }
  const days = Math.min(workouts * 2.5, 365);
  for (const index of range(workouts)) {
    const { id: routineId, moves } = routines[index % routines.length];
    const startedAt = (today - days + Math.floor(index * days / workouts)) * DAY + 17 * 3_600_000;
    const sets = range(20).map((place) => new ImportedSet({ id: runner.mint(TrainingSet), exerciseId: new Id(moves[Math.floor(place / 4)], Exercise),
      weightKg: 40 + (index % 36) * 1.25, reps: 5 + (place % 6), completedAt: new Instant(startedAt + (place + 1) * 180_000) }));
    await write(browser, runner.run(ImportSession({ id: runner.mint(Session), startedAt: new Instant(startedAt),
      finishedAt: new Instant(startedAt + 21 * 180_000), sets, routineId: index % 5 === 4 ? null : routineId })));
  }
  for (const ago of range(90)) {
    const id = Id.ofDay(LocalDay.civil(today - ago), WeighIn);
    await write(browser, runner.run(SaveWeighIn(Draft.new(new WeighInValue(id)).edit(() => new WeighInValue(id, 80 - (ago % 10) / 10)))));
  }
  await settled(browser, () => browser.unsent === 0);
  console.log(`  4 routines, ${workouts} workouts of 20 sets, 90 weigh-ins`);
}

const HUES = ['terracotta', 'olive', 'gold', 'brick', 'sky', 'plum'];

// `count` steps, each after one or two of those before it.
function stepsNamed(name, count) {
  const steps = range(count).map((index) => ({ key: `k${index}`, label: `${name} step ${index + 1}`, color: HUES[index % HUES.length],
    description: range(1 + (index % 12)).map((line) => SENTENCES[(index + line) % SENTENCES.length]).join('\n') }));
  const links = range(count).slice(1).flatMap((index) => [[`k${Math.floor((index - 1) / 2)}`, `k${index}`],
    ...(index > 6 && index % 4 === 0 ? [[`k${index - 3}`, `k${index}`]] : [])]);
  return { steps, links };
}

async function fillRoadmaps(account, token) {
  const browser = await openRoom('/roadmap', roadmap, account, token);
  const run = (act) => write(browser, browser.runner.runAct(act));
  let steps = 0, roadmaps = 0;
  const planted = [];
  const grow = async (tree, name, ids, depth) => {
    for (const index of range(Math.floor(ids.length / 3))) await run(Complete(tree, ids[index]));
    for (const index of [2, 5]) {
      await run(AddSubtask(tree, ids[index], 'Small task', { done: index === 2 }));
      await run(AddSubtask(tree, ids[index], 'Big task'));
      await run(AddStepLink(tree, ids[index], { url: 'https://example.com/a', title: 'Example' }));
    }
    if (depth === 3) return;
    for (const index of depth === 0 ? [ids.length - 1, ids.length - 3] : [ids.length - 1]) {
      const { subtree } = await run(new CreateSubtree(tree, ids[index]));
      const made = await run(new ImportSteps(subtree, stepsNamed(`${name}.${index}`, 12)));
      const below = Object.values(made.ids ?? made.steps ?? made).map(String);
      steps += below.length;
      roadmaps += 1;
      await settled(browser, () => browser.unsent === 0);
      await grow(subtree, `${name}.${index}`, below, depth + 1);
    }
  };
  for (const index of range(12)) {
    const name = `Roadmap ${index + 1}`;
    const { tree, steps: ids } = await run(new CreateRoadmap(name, stepsNamed(name, index === 0 ? 160 : 24)));
    const own = Object.values(ids).map(String);
    steps += own.length;
    roadmaps += 1;
    planted.push({ tree: String(tree), own });
    await settled(browser, () => browser.unsent === 0);
    await grow(String(tree), name, own, index < 5 ? 0 : 3);
  }
  for (const [index, { tree, own }] of planted.entries()) if (index > 0) await run(SetPointer(tree, own[10], planted[index - 1].tree));
  await run(SetPointer(planted[0].tree, planted[0].own[20], planted[11].tree));
  await settled(browser, () => browser.unsent === 0);
  console.log(`  ${roadmaps} roadmaps, ${steps} steps`);
}

await ask('POST', '/v1/auth/magic-link', { email, door: 'app' });
const { user, session } = await ask('POST', '/v1/auth/verify-code', { email, code, sessionTransport: 'bearer' });
await fillJournal(user.id, session);
await fillGym(user.id, session);
await fillRoadmaps(user.id, session);
await ask('POST', '/v1/auth/logout', {}, session);
console.log(`the grown account is ready; writing it took ${Math.round(process.resourceUsage().maxRSS / 1024)} MB at most`);
process.exit(0);
