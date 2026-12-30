#!/usr/bin/env node
// Fills the account a store's reviewer signs in to (services/accounts/AUTH.md, The reviewer's account) with the invented person of
// sample.mjs. It signs in as the reviewer does, by the code that never changes, writes each room through the web's own engine
// and domain, turns Echoes on and leaves Coach and Talk unasked, reads each room back in a second browser and signs out. A
// room that holds anything already is left as it stands, so a run that broke off is run again. It prints counts and never the
// address, the code or the session.
// Run: WINDMILL_ORIGIN=https://windmill.works WINDMILL_REVIEWER_EMAIL=… WINDMILL_REVIEWER_CODE=… node tools/reviewer-account/fill.mjs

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
import { Complete } from '../../web/src/products/roadmap/domain/progress.js';
import { CreateRoadmap, Roadmap } from '../../web/src/products/roadmap/domain/roadmaps.js';
import * as sample from './sample.mjs';

const DAY = 86_400_000;
const { WINDMILL_ORIGIN: origin, WINDMILL_REVIEWER_EMAIL: email, WINDMILL_REVIEWER_CODE: code } = process.env;
if (!origin || !email || !code) throw new Error('WINDMILL_ORIGIN, WINDMILL_REVIEWER_EMAIL and WINDMILL_REVIEWER_CODE are required');

const now = Date.now();
const today = LocalDay.civil(Math.floor(now / DAY));
const dayAgo = (days) => LocalDay.civil(Math.floor(now / DAY) - days);
// The hour of the evening workouts, that many days ago.
const eveningAgo = (days) => (Math.floor(now / DAY) - days) * DAY + 17 * 3_600_000;

async function ask(method, path, body, token) {
  const reply = await fetch(origin + path, { method, signal: AbortSignal.timeout(20_000),
    headers: { 'Content-Type': 'application/json', ...(token ? { Authorization: `Bearer ${token}` } : {}) },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }) });
  const text = await reply.text();
  if (!reply.ok) throw new Error(`${method} ${path} answered ${reply.status}`);
  return text === '' ? null : JSON.parse(text);
}

// Runs one write as a browser does, its gesture let go at once so the engine sends it.
async function write(browser, outcome) {
  const { kind, receipt, refusal, result } = await outcome;
  if (kind !== 'committed') throw new Error(`a write was ${kind}: ${JSON.stringify(refusal ?? null)}`);
  await browser.runner.release(receipt.gestureId);
  return result;
}

const journal = {
  name: 'journal pages', path: '/journal', product: { registry: journalRegistry, scope: JOURNAL_SCOPE, refusals: JournalRefusals },
  count: (browser) => browser.read((reader) => reader.inScope(JOURNAL_SCOPE, (scope) => scope.repository(Page).all('drawn')
    .filter((page) => page.document.isWritten).length)),
  expected: sample.pages.length,
  async fill(browser) {
    for (const [daysAgo, body] of [...sample.pages].reverse()) {
      await write(browser, browser.runner.run(new SavePage({ day: dayAgo(daysAgo), document: new PageDocument({ body }), typedOver: new PageDocument() })));
    }
  },
};

const gym = {
  name: 'workouts', path: '/gym', product: { registry: gymRegistry, scope: Session.scope, refusals: GymRefusals },
  count: (browser) => browser.read((reader) => reader.inScope(Session.scope, (scope) => scope.repository(Session).all('drawn').length)),
  expected: sample.workouts.length,
  async fill(browser) {
    const { runner } = browser;
    const routines = new Map();
    for (const [position, { name, entries }] of sample.routines.entries()) {
      const id = runner.mint(Routine);
      const lines = entries.map(({ exercise, sets, reps, kg, restSeconds }) =>
        new RoutineEntry(new Id(exercise, Exercise), Array.from({ length: sets }, () => new SetTarget(reps, kg)), restSeconds));
      await write(browser, runner.run(SaveRoutine(Draft.new(new RoutineValue(id)).edit(() => new RoutineValue(id, name, position, lines)))));
      routines.set(name, { id, entries });
    }

    for (const [daysAgo, name, stepsToGo] of sample.workouts) {
      const { id: routineId, entries } = routines.get(name);
      const startedAt = eveningAgo(daysAgo);
      let at = startedAt + 5 * 60_000;
      const sets = entries.flatMap(({ exercise, sets: count, reps, kg, restSeconds, climbs }) => Array.from({ length: count }, () => {
        const set = new ImportedSet({ id: runner.mint(TrainingSet), exerciseId: new Id(exercise, Exercise),
          weightKg: climbs ? kg - stepsToGo * 2.5 : kg, reps, completedAt: new Instant(at) });
        at += (restSeconds + 45) * 1000;
        return set;
      }));
      await write(browser, runner.run(ImportSession({ id: runner.mint(Session), startedAt: new Instant(startedAt),
        finishedAt: new Instant(at), sets, routineId })));
    }

    for (const [daysAgo, kg] of sample.weighIns) {
      const id = Id.ofDay(dayAgo(daysAgo), WeighIn);
      await write(browser, runner.run(SaveWeighIn(Draft.new(new WeighInValue(id)).edit(() => new WeighInValue(id, kg)))));
    }
  },
};

const roadmaps = {
  name: 'roadmaps', path: '/roadmap', product: roadmap,
  count: (browser) => browser.read((reader) => reader.inScope(roadmap.scope, (scope) => scope.repository(Roadmap).all('drawn').length)),
  expected: sample.roadmaps.length,
  async fill(browser) {
    // The app opens the newest first, so the sample's first is planted last.
    for (const { title, steps, done } of [...sample.roadmaps].reverse()) {
      const planted = await write(browser, browser.runner.runAct(new CreateRoadmap(title, {
        steps: steps.map(([key, label, color, description]) => ({ key, label, color, description })),
        links: steps.flatMap(([key, , , , follows]) => follows.map((from) => [from, key])) })));
      for (const key of done) await write(browser, browser.runner.runAct(Complete(String(planted.tree), String(planted.steps[key]))));
    }
  },
};

// Sends and pulls until `isDone`, at most a minute.
async function settled(browser, isDone) {
  for (const end = Date.now() + 60_000; Date.now() < end; await new Promise((done) => setTimeout(done, 200))) {
    await browser.settle();
    if (await isDone()) return;
  }
  throw new Error('the service did not take or give everything within a minute');
}

// A browser that has all the room holds, so that a room read as empty is empty.
async function openRoom(room, account, token) {
  const { product } = room;
  const browser = await ProductBrowser.open({ service: origin + room.path, account, token, product });
  await settled(browser, () => browser.read((reader) => reader.inScope(product.scope, (scope) => scope.firstPullComplete())));
  return browser;
}

async function fillRoom(room, account, token) {
  const browser = await openRoom(room, account, token);
  const held = await room.count(browser);
  if (held > 0) return console.log(`  as it stood  ${held} ${room.name}`);

  await room.fill(browser);
  await settled(browser, () => browser.unsent === 0);

  const read = await room.count(await openRoom(room, account, token));
  if (read !== room.expected) throw new Error(`${room.name}: ${read} of ${room.expected} read back`);
  console.log(`  filled       ${read} ${room.name}`);
}

await ask('POST', '/v1/auth/magic-link', { email, door: 'app' });
const { user, session } = await ask('POST', '/v1/auth/verify-code', { email, code, sessionTransport: 'bearer' });
await ask('PATCH', '/v1/me', { name: sample.name }, session);
await ask('PUT', '/v1/me/ai-services/echoes', { answer: 'on', answeredAt: now }, session);
for (const room of [journal, gym, roadmaps]) await fillRoom(room, user.id, session);
await ask('POST', '/v1/auth/logout', {}, session);
console.log(`the reviewer's account is ready, counted from ${today.text}`);
process.exit(0);
