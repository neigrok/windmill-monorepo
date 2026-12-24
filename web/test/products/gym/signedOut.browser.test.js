import assert from 'node:assert/strict';
import { mkdirSync } from 'node:fs';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { GymProduct } from '../../../../packages/api-contract/sync/reference/gym/product.js';
import { hello, pull } from '../../../../packages/api-contract/sync/reference/server/pull.js';
import { push } from '../../../../packages/api-contract/sync/reference/server/push.js';
import { Id } from '../../../src/platform/domain-kit/entities.js';
import { Instant } from '../../../src/platform/domain-kit/time.js';
import { registry } from '../../../src/products/gym/registry.js';
import { gym as engineRegistry } from '../../platform/sync/registries.js';
import { Catalogue, Exercise, RenameExercise } from '../../../src/products/gym/domain/catalogue.js';
import { ChangePreferences, Preferences } from '../../../src/products/gym/domain/preferences.js';
import { SeedExercises } from '../../../src/products/gym/domain/seedExercises.js';
import { Session, TrainingSet, TrainingSetValue } from '../../../src/products/gym/domain/training.js';
import { AppendSet, ImportedSet, ImportSession, StartSession } from '../../../src/products/gym/domain/trainingActions.js';
import { Harness } from '../../platform/domain-kit/harness.js';
import { beacon, nobodySignedIn } from '../roadmap/browserFixture.js';
import { catalogImports } from '../../../scripts/catalogs.js';

// The gym room signed out (web-device-parity §3, WD8), the sign-in that joins its work to an account holding training of
// its own (WD9), and a start that lost a race (§4, WD4.3), in Chromium: the real account provider and shell over the
// browser's own engine, and every `/v1` request answered by the engine's reference server, which a phone of the same
// account (the domain harness) writes to as well. `WM_GYM_SHOTS` names a folder for the boards' screenshots.
const root = fileURLToPath(new URL('../../../', import.meta.url));
const repo = fileURLToPath(new URL('../../../../', import.meta.url));
const shots = process.env.WM_GYM_SHOTS ?? null;
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import AuthProvider from '/src/shell/auth/AuthProvider.jsx';
import { SignInDoorProvider } from '/src/shell/auth/SignInDoor.jsx';
import { Shell } from '/src/shell/chrome/Shell.jsx';
import { ActionRunner, EngineReplica } from '/src/platform/domain-kit/runner.js';
import { Id } from '/src/platform/domain-kit/entities.js';
import { Instant } from '/src/platform/domain-kit/time.js';
import { createGymApi, deviceZone } from '/src/products/gym/gymRuntime.js';
import { Exercise } from '/src/products/gym/domain/catalogue.js';
import { Routine } from '/src/products/gym/domain/routines.js';
import { Session, TrainingSet, TrainingSetValue } from '/src/products/gym/domain/training.js';
import { AppendSet, FinishSession, StartSession } from '/src/products/gym/domain/trainingActions.js';
import { registry } from '/src/products/gym/registry.js';
import { deviceReplicas } from '/src/shell/replicas.js';
import '/src/styles/global.css';

// The page's replicas, as the app's entry builds them.
const replicas = deviceReplicas();
const gymReplica = replicas.of('gym');
let root = null;
const draw = () => root.render(React.createElement(AuthProvider, { replicas }, React.createElement(SignInDoorProvider, null,
  React.createElement(Shell, { location: { pathname: '/app/gym', hash: window.location.hash, search: '' } }))));
window.mount = (hash) => {
  window.location.hash = hash;
  root = createRoot(document.getElementById('root'));
  draw();
  window.addEventListener('hashchange', draw);
};
window.replica = () => gymReplica.engine?.getSnapshot() ?? null;
window.gym = () => createGymApi(gymReplica.engine);
window.notices = () => gymReplica.engine.observe('self/gym').getSnapshot().notices;
window.saved = () => gymReplica.engine.readDeviceRows('gym')['rack:adoption'] ?? null;
// A workout the person logs in this tab, through the gym domain on this page's engine: its start, each set, and its finish
// when \`finishedAt\` is given.
window.logWorkout = async ({ id, routineId = null, startedAt, sets, finishedAt = null }) => {
  const engine = gymReplica.engine;
  const runner = new ActionRunner(new EngineReplica(engine), registry, deviceZone);
  const session = new Id(id, Session);
  const started = await runner.run(StartSession({ id: session, routineId: routineId === null ? null : new Id(routineId, Routine), startedAt: new Instant(startedAt) }));
  if (started.kind !== 'committed') throw new Error('the start was ' + started.kind);
  for (const [index, set] of sets.entries()) {
    const logged = await runner.run(AppendSet(new TrainingSetValue(new Id(id + 's' + index, TrainingSet), session, new Id(set.exerciseId, Exercise),
      set.weightKg, set.reps, new Instant(set.completedAt))));
    if (logged.kind !== 'committed') throw new Error('a set was ' + logged.kind);
  }
  if (finishedAt !== null && (await runner.run(FinishSession({ id: session, finishedAt: new Instant(finishedAt) }))).kind !== 'committed') throw new Error('the finish failed');
};
// The days a weigh-in is written for, local to this browser: \`ago\` days before today.
window.dayAgo = (ago) => {
  const day = new Date();
  day.setDate(day.getDate() - ago);
  return day.getFullYear() + '-' + String(day.getMonth() + 1).padStart(2, '0') + '-' + String(day.getDate()).padStart(2, '0');
};
window.entryReady = true;
`;

let server, browser, origin;
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-gym-signed-out-test`,
    define: { 'import.meta.env.VITE_API_BASE_URL': JSON.stringify('') },
    plugins: [catalogImports(), { name: 'gym-signed-out-test', enforce: 'pre',
      resolveId(id) {
        if (id === '/gym-signed-out-entry.js') return '\0gym-signed-out-entry';
        if (id.endsWith('/telemetry/beacon.js')) return '\0gym-signed-out-events';
        if (id.endsWith('/telemetry/sentry.js')) return '\0gym-signed-out-issues';
      },
      load(id) {
        if (id === '\0gym-signed-out-entry') return entry;
        if (id === '\0gym-signed-out-events') return beacon;
        if (id === '\0gym-signed-out-issues') return 'export function captureError(product, operation) { (window.issues ??= []).push(operation); }';
      },
      configureServer(vite) {
        vite.middlewares.use('/gym-signed-out', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><title>Gym signed out test</title><meta name="viewport" content="width=device-width"><div id="root"></div><script type="module" src="/gym-signed-out-entry.js"></script>');
        });
      },
    }], optimizeDeps: { include: ['react', 'react-dom/client'] },
    server: { host: '127.0.0.1', port: 0, fs: { allow: [repo] } } });
  await server.listen(0);
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({ headless: true });
})();
after(async () => {
  try { await ready; } finally { await browser?.close(); await server?.close(); }
});

const minute = 60_000;
// The day an instant `ago` before now falls on, as the room says it: today, or yesterday just after midnight.
const dayBefore = (ago) => (new Date(Date.now() - ago).toDateString() === new Date().toDateString() ? 'today' : 'yesterday');
const capital = (word) => word[0].toUpperCase() + word.slice(1);

// Account A on the reference server, its phone the domain harness writing through the same state the page reads: a workout
// finished yesterday, so the account holds training, and, when `open`, a workout started on the phone ten minutes ago.
async function account(t, { open = false } = {}) {
  const phone = await Harness.open({ registry, product: new GymProduct(), scope: Session.scope, start: Date.now() });
  t.after(() => phone.close());
  phone.server.product.seeds = Object.fromEntries(SeedExercises.all.map((seed) => [String(seed.id.record), seed.fields()]));
  const yesterday = Date.now() - 24 * 60 * minute;
  const done = await phone.runner.run(ImportSession({ id: new Id('phoneDone1', Session), startedAt: new Instant(yesterday), finishedAt: new Instant(yesterday + 40 * minute),
    sets: [new ImportedSet({ id: new Id('phoneDone1s0', TrainingSet), exerciseId: new Id('deadlift', Exercise), weightKg: 140, reps: 5, completedAt: new Instant(yesterday + 10 * minute) })] }));
  assert.equal(done.kind, 'committed');
  if (open) assert.equal((await phone.runner.run(StartSession({ id: new Id('phoneOpen1', Session), startedAt: new Instant(Date.now() - 10 * minute) }))).kind, 'committed');
  await phone.sync();
  return phone;
}

// A browser of its own whose `/v1` the reference server answers over `phone`'s state, signed in as A once `seat.signedIn`.
// What the page sends that the server does not serve is held, as no answer at all, so no failed load reaches the console.
async function visit(t, phone, { signedIn, hash = '#/gym/routines', width = 1440, height = 1000 }) {
  await ready;
  const context = await browser.newContext({ viewport: { width, height } });
  context.setDefaultTimeout(20000);
  t.after(() => context.close());
  const seat = { signedIn };
  await context.routeWebSocket(/\/v1\//, () => {});
  await context.route('**/v1/**', async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    const json = (status, body) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
    const account = seat.signedIn ? 'A' : null;
    if (path === '/v1/me') return account ? json(200, { user: { id: 'A', name: 'Ann' }, session: 's1' }) : json(401, { error: 'sign in' });
    if (path === '/gym/v1/sync/hello') {
      const answer = hello({ state: phone.world.server, registry: engineRegistry, account, serverTime: Date.now() });
      return json(answer.status, answer.body);
    }
    if (path === '/gym/v1/sync/push' || path === '/gym/v1/sync/pull') {
      const out = (path.endsWith('push') ? push : pull)({ state: phone.world.server, registry: engineRegistry, product: phone.world.product, account,
        request: request.postDataJSON(), serverNow: Date.now() });
      phone.world.server = out.state;
      return json(out.response.status, out.response.body);
    }
    return undefined;
  });
  const page = await context.newPage();
  const failures = [];
  page.on('pageerror', (error) => failures.push(error.message));
  page.on('console', (message) => { if (message.type() === 'error' && !nobodySignedIn(message)) failures.push(message.text()); });
  t.after(() => assert.deepEqual(failures, [], 'the page logged no error'));
  await page.goto(`${origin}/gym-signed-out`);
  await page.waitForFunction(() => window.entryReady);
  await page.evaluate((at) => window.mount(at), hash);
  await page.waitForFunction(() => window.replica()?.state === 'anon' || window.replica()?.state === 'bound');
  return { context, page, seat };
}

// Signed out: two routines, three weigh-ins and an open workout on Push day with one set, written by the person in this tab;
// with `finished`, a Pull day finished earlier today as well.
async function signedOutWork(page, { finished = false } = {}) {
  await page.evaluate(async ({ now, finished }) => {
    const gym = window.gym();
    const entries = (ids) => ids.map((exerciseId) => ({ exerciseId, sets: [{ reps: 8 }, { reps: 8 }, { reps: 8 }] }));
    await gym.createRoutine({ id: 'rt_pushday1', name: 'Push day', position: 0, entries: entries(['bench-press', 'overhead-press']) });
    await gym.createRoutine({ id: 'rt_pullday1', name: 'Pull day', position: 1, entries: entries(['deadlift']) });
    for (const ago of [7, 3, 0]) await gym.saveBodyweight(window.dayAgo(ago), { weightKg: 80 + ago / 10 });
    if (finished) await window.logWorkout({ id: 'pullday01', routineId: 'rt_pullday1', startedAt: now - 3 * 60 * 60_000,
      sets: [{ exerciseId: 'deadlift', weightKg: 120, reps: 5, completedAt: now - 170 * 60_000 }], finishedAt: now - 150 * 60_000 });
    await window.logWorkout({ id: 'pushday01', routineId: 'rt_pushday1', startedAt: now - 2 * 60_000,
      sets: [{ exerciseId: 'bench-press', weightKg: 60, reps: 8, completedAt: now - 60_000 }] });
  }, { now: Date.now(), finished });
}

// The question the sign-in asks, as its dialog draws it.
async function question(page) {
  const dialog = page.getByRole('dialog', { name: 'Add to your account?', exact: true });
  await dialog.locator('.wm-decision-lead').waitFor();
  return { dialog, said: {
    lead: await dialog.locator('.wm-decision-lead').innerText(),
    items: await dialog.locator('.wm-decision-items li').evaluateAll((rows) => rows.map((row) => [...row.children].map((part) => part.textContent))),
    note: await dialog.locator('.wm-decision-note').innerText(),
    answers: await dialog.getByRole('button').allInnerTexts(),
  } };
}

const events = (page, name) => page.evaluate((wanted) => (window.events ?? []).filter((event) => event.name === wanted).map((event) => event.props), name);
const shoot = async (page, name) => {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  await page.waitForFunction(() => document.getAnimations().every((animation) => animation.playState !== 'running'));
  await page.screenshot({ path: `${shots}/${name}.png` });
};

test('Chromium: signed out, the gym room is the room on the browser’s copy, without the account’s doors (WD8.1–8.3)', async (t) => {
  const phone = await account(t);
  const { page } = await visit(t, phone, { signedIn: false });
  await page.waitForFunction(() => window.replica().state === 'anon');
  await signedOutWork(page, { finished: true });
  await page.locator('.gym-routine-name', { hasText: 'Pull day' }).waitFor();
  assert.deepEqual(await page.locator('.gym-routine-name').allTextContents(), ['Push day', 'Pull day']);
  assert.equal(await page.locator('.gym-coach-door').count(), 0, 'no sign-in pitch stands in the room’s place');
  await page.getByRole('button', { name: 'More for Pull day', exact: true }).click();
  assert.deepEqual(await page.getByRole('menuitem').allInnerTexts(), ['Delete'], 'Log past, a server command, is left out');
  await page.keyboard.press('Escape');
  await shoot(page, 'wd8.1-1440');
  await page.setViewportSize({ width: 390, height: 844 });
  await shoot(page, 'wd8.1-390');
  await page.setViewportSize({ width: 1440, height: 1000 });

  // The workouts saved for the account, as the hook before a sign-in saves them, are no copy to offer while signed out.
  await page.evaluate(() => window.gym().saveSignedOutWorkouts());
  assert.deepEqual(Object.keys(await page.evaluate(() => window.saved())).sort(), ['pullday01', 'pushday01']);
  await page.evaluate(() => { window.location.hash = '#/gym/log'; });
  await page.locator('.gym-day-band .gym-col-routine', { hasText: 'Pull day' }).waitFor();
  assert.deepEqual({
    share: await page.locator('.wm-head-actions-wide [aria-label="Share log"]').count(),
    past: await page.locator('.wm-head-actions-wide').getByText('Add past workout').count(),
    weigh: await page.locator('.wm-head-actions-wide [aria-label="Weigh in"]').isVisible(),
    copies: await page.locator('.gym-browser-copies').count(),
    said: await page.getByText(/this (browser|device)/i).count(),
  }, { share: 0, past: 0, weigh: true, copies: 0, said: 0 }, 'The log reads the browser’s training, says nothing of where it is kept, and leaves out the account’s doors');

  // The past-workout form and a finished workout's corrections are server commands a signed-out replica never sends (R-5):
  // their addresses draw The log at the workout's day, as it was logged, with no form and no set to fix.
  await page.evaluate(() => { window.location.hash = '#/gym/backfill'; });
  await page.locator('.gym-day-band .gym-col-routine', { hasText: 'Pull day' }).waitFor();
  assert.equal(await page.locator('.gym-routine-pick').count(), 0, 'Add past workout’s address draws The log');
  for (const hash of ['#/gym/session/pullday01/edit', '#/gym/session/pullday01/set/pullday01s0/edit']) {
    await page.evaluate((at) => { window.location.hash = at; }, hash);
    await page.locator('[data-session="pullday01"] .gym-col-routine', { hasText: 'Pull day' }).waitFor();
    assert.deepEqual({ editor: await page.locator('.gym-workout-editor').count(), fix: await page.getByRole('dialog', { name: 'Fix set' }).count(),
      fixable: await page.locator('[data-session="pullday01"] [data-set]').count(), sets: await page.locator('[data-session="pullday01"] .gym-cell').count() },
    { editor: 0, fix: 0, fixable: 0, sets: 1 }, `${hash} draws the workout as it was logged`);
  }

  for (const hash of ['#/gym/coach', '#/gym/notes']) {
    await page.evaluate((at) => { window.location.hash = at; }, hash);
    const door = page.locator('.gym-coach-door');
    await door.waitFor();
    assert.deepEqual([await door.locator('h1').innerText(), await door.locator('.gym-coach-door-line').innerText(), await door.getByRole('button').innerText()],
      ['Coach', 'Coach reads your training and suggests changes you apply. Sign in to use it.', 'Sign in'], `${hash} is Coach’s door`);
  }
  // WD8.3: at the head of the reading column wide; on a phone in the reach band, 24px above what stands under the page (the
  // tab bar, here the open workout's bar over it), Sign in as wide as the column.
  const doorAt = () => page.evaluate(() => {
    const box = (selector) => document.querySelector(selector).getBoundingClientRect();
    const [door, title, button, page] = [box('.gym-coach-door'), box('.gym-coach-door h1'), box('.gym-coach-door button'), box('.gym-scroll')];
    return { x: Math.round(door.x), y: Math.round(title.y), width: Math.round(door.width), button: Math.round(button.width), overWhatIsBelow: Math.round(page.bottom - door.bottom) };
  });
  const wide = await doorAt();
  assert.deepEqual({ x: wide.x, y: wide.y, width: wide.width, button: wide.button < 120 }, { x: 400, y: 120, width: 640, button: true });
  await shoot(page, 'wd8.3-1440');
  await page.setViewportSize({ width: 390, height: 844 });
  await page.waitForFunction(() => document.querySelector('.gym-coach-door button').getBoundingClientRect().width > 300);
  const narrow = await doorAt();
  assert.deepEqual({ x: narrow.x, width: narrow.width, button: narrow.button, overWhatIsBelow: narrow.overWhatIsBelow }, { x: 16, width: 358, button: 358, overWhatIsBelow: 24 });
  await shoot(page, 'wd8.3-390');
  await page.setViewportSize({ width: 1440, height: 1000 });
  assert.deepEqual(await page.evaluate(() => window.issues ?? []), []);
});

test('Chromium: a sign-in into an account with training asks once in gym’s count; Add joins the work, and the open workout the account cannot take waits In this browser until kept as finished (WD9.1, WD9.3)', async (t) => {
  const phone = await account(t, { open: true });
  const { page, seat } = await visit(t, phone, { signedIn: false });
  await page.waitForFunction(() => window.replica().state === 'anon');
  await signedOutWork(page);
  seat.signedIn = true;
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  const { dialog, said } = await question(page);
  assert.deepEqual(said, {
    lead: 'This browser has 1 workout, 2 routines, and 3 weigh-ins from before you signed in. Your account already has training.',
    items: [['1 workout', `Push day · ${dayBefore(2 * minute)}`], ['2 routines', 'Push day · Pull day'], ['3 weigh-ins', `since ${await page.evaluate(() => {
      const day = new Date();
      day.setDate(day.getDate() - 7);
      return `${day.getDate()} ${['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'][day.getMonth()]}`;
    })}`]],
    note: 'Add them, or discard them from this browser.',
    answers: ['Cancel sign-in', 'Discard', 'Add'],
  });
  await shoot(page, 'wd9.1-1440');
  await page.setViewportSize({ width: 390, height: 844 });
  await page.locator('.wm-decision--page').waitFor();
  assert.deepEqual(await page.getByRole('dialog').getByRole('button').allInnerTexts(), ['Add', 'Discard', 'Cancel sign-in']);
  await shoot(page, 'wd9.1-390');
  await page.setViewportSize({ width: 1440, height: 1000 });
  await page.locator('.wm-decision--dialog').waitFor();

  await page.getByRole('dialog').getByRole('button', { name: 'Add', exact: true }).click();
  await dialog.waitFor({ state: 'detached' });
  await page.waitForFunction(() => window.replica().state === 'bound');
  await page.evaluate(() => { window.location.hash = '#/gym/log'; });
  const card = page.locator('.gym-browser-copies.is-wide .gym-browser-copy');
  await card.locator('.gym-browser-copy-line', { hasText: 'Your account has a workout open.' }).waitFor();
  assert.deepEqual([await page.locator('.gym-browser-copies.is-wide h2').innerText(), await card.locator('.gym-browser-copy-title').innerText(),
    (await card.locator('.gym-browser-copy-meta').innerText()).replace(/\d{2}:\d{2}/, 'HH:MM'), await card.getByRole('button').allInnerTexts()],
  ['IN THIS BROWSER', 'Push day', `${capital(dayBefore(2 * minute))}, HH:MM · 1 set`, ['⋯', 'Keep as finished']]);
  await shoot(page, 'wd9.3-1440');
  await card.getByRole('button', { name: 'Keep as finished', exact: true }).click();
  await page.locator('.gym-browser-copies').first().waitFor({ state: 'detached' });
  await page.locator('.gym-day-band .gym-col-routine', { hasText: 'Push day' }).waitFor();
  assert.deepEqual({
    decision: await events(page, 'gym_signin_decision'),
    recovery: await events(page, 'gym_recovery'),
    issues: await page.evaluate(() => window.issues ?? []),
  }, { decision: [{ step: 'shown', count_bucket: '6-20' }, { step: 'add', count_bucket: '6-20' }], recovery: [{ outcome: 'kept', reason: 'session-open' }], issues: [] });
  await page.evaluate(() => { window.location.hash = '#/gym/routines'; });
  await page.locator('.gym-routine-name', { hasText: 'Pull day' }).waitFor();
  assert.deepEqual(await page.locator('.gym-routine-name').allTextContents(), ['Push day', 'Pull day'], 'the routines joined the account');
});

test('Chromium: Discard asks again in the browser’s words, and its Discard leaves the account’s training alone and the browser’s work gone (WD9.2)', async (t) => {
  const phone = await account(t);
  const { page, seat } = await visit(t, phone, { signedIn: false });
  await page.waitForFunction(() => window.replica().state === 'anon');
  await signedOutWork(page);
  seat.signedIn = true;
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  const { dialog } = await question(page);
  await dialog.getByRole('button', { name: 'Discard', exact: true }).click();
  const confirm = page.getByRole('dialog', { name: 'Discard 1 workout, 2 routines, and 3 weigh-ins?', exact: true });
  await confirm.waitFor();
  assert.deepEqual([await confirm.locator('.wm-decision-lead').innerText(), await confirm.getByRole('button').allInnerTexts()],
    ['They are deleted from this browser. You can’t undo this.', ['Cancel', 'Discard']]);
  await shoot(page, 'wd9.2-1440');
  await confirm.getByRole('button', { name: 'Cancel', exact: true }).click();
  await question(page);
  await page.getByRole('dialog').getByRole('button', { name: 'Discard', exact: true }).click();
  await confirm.getByRole('button', { name: 'Discard', exact: true }).click();
  await confirm.waitFor({ state: 'detached' });
  await page.waitForFunction(() => window.replica().state === 'bound');
  await page.evaluate(() => { window.location.hash = '#/gym/log'; });
  await page.locator('.gym-day-band .gym-col-routine').first().waitFor();
  assert.deepEqual({
    log: await page.locator('.gym-day-band .gym-col-routine').allTextContents(),
    copies: await page.locator('.gym-browser-copies').count(),
    decision: await events(page, 'gym_signin_decision'),
    issues: await page.evaluate(() => window.issues ?? []),
  }, { log: ['Free session'], copies: 0, decision: [{ step: 'shown', count_bucket: '6-20' }, { step: 'discard', count_bucket: '6-20' }], issues: [] });
  await page.evaluate(() => { window.location.hash = '#/gym/routines'; });
  await page.locator('.gym-routines, .gym-plan-empty').first().waitFor();
  assert.equal(await page.locator('.gym-routine-name').count(), 0, 'the browser’s routines did not reach the account');
});

test('Chromium: a start that lost the race to the phone’s keeps its sets: the toast once, its sets In this browser, kept as finished (WD4.3)', async (t) => {
  const phone = await account(t);
  const { context, page } = await visit(t, phone, { signedIn: true, hash: '#/gym/log' });
  await page.locator('.gym-day-band .gym-col-routine', { hasText: 'Free session' }).waitFor();
  await context.setOffline(true);
  await page.evaluate(async (now) => window.logWorkout({ id: 'lostrace01', startedAt: now - 3 * 60_000, sets: [
    { exerciseId: 'back-squat', weightKg: 100, reps: 5, completedAt: now - 2 * 60_000 }, { exerciseId: 'back-squat', weightKg: 105, reps: 5, completedAt: now - 60_000 }] }), Date.now());
  await page.evaluate(() => { window.location.hash = '#/gym/workout'; });
  await page.locator('.gym-live-rack').waitFor();
  phone.world.now = Date.now();
  const phoneOpen = new Id('phoneOpen2', Session);
  assert.equal((await phone.runner.run(StartSession({ id: phoneOpen, startedAt: new Instant(Date.now() - 6 * minute) }))).kind, 'committed');
  assert.equal((await phone.runner.run(AppendSet(new TrainingSetValue(new Id('phoneOpen2s0', TrainingSet), phoneOpen, new Id('bench-press', Exercise), 60, 8,
    new Instant(Date.now() - 5 * minute))))).kind, 'committed');
  await phone.sync();
  await context.setOffline(false);
  const toast = page.locator('.gym-toast-slot', { hasText: 'Your account already had a workout open. Your 2 sets are in The log.' });
  await toast.waitFor();
  // WD4.3: the voice never covers the rack, Log set or the reps, and is as wide as 560px allows.
  const clearOfRack = () => page.evaluate(() => {
    const slot = document.querySelector('.gym-toast-slot').getBoundingClientRect();
    const rack = document.querySelector('.gym-live-rack').getBoundingClientRect();
    return { clear: slot.bottom <= rack.top || slot.top >= rack.bottom, width: Math.round(slot.width) };
  });
  await page.locator('.gym-live-movement-title', { hasText: 'Bench Press' }).waitFor();
  assert.deepEqual(await clearOfRack(), { clear: true, width: 560 });
  await shoot(page, 'wd4.3-1440');
  await page.setViewportSize({ width: 390, height: 844 });
  await page.waitForFunction(() => getComputedStyle(document.querySelector('.gym-live-rack')).position === 'fixed');
  assert.deepEqual(await clearOfRack(), { clear: true, width: 358 });
  await shoot(page, 'wd4.3-390');
  await page.setViewportSize({ width: 1440, height: 1000 });
  await toast.getByRole('button', { name: 'View sets', exact: true }).click();
  const card = page.locator('.gym-browser-copies.is-wide .gym-browser-copy');
  await card.locator('.gym-browser-copy-line', { hasText: 'Your account has a workout open.' }).waitFor();
  assert.deepEqual([await card.locator('.gym-browser-copy-title').innerText(), (await card.locator('.gym-browser-copy-meta').innerText()).replace(/\d{2}:\d{2}/, 'HH:MM')],
    ['Free session', `${capital(dayBefore(3 * minute))}, HH:MM · 2 sets`]);
  await card.getByRole('button', { name: 'Keep as finished', exact: true }).click();
  await page.locator('.gym-browser-copies').first().waitFor({ state: 'detached' });
  await page.locator('.gym-day-band .gym-col-routine').nth(1).waitFor();
  assert.deepEqual({ recovery: await events(page, 'gym_recovery'), issues: await page.evaluate(() => window.issues ?? []) },
    { recovery: [{ outcome: 'saved', reason: 'session-open' }, { outcome: 'kept', reason: 'session-open' }], issues: [] }, 'saved, and so said, once');
});

test('Chromium: a sign-in asks of movements and settings too, in words of their own, and its Discard leaves the account’s names and settings alone (WD9, consistency 7d)', async (t) => {
  const phone = await account(t);
  assert.equal((await phone.runner.run(new RenameExercise(new Id('bench-press', Exercise), 'Bench (account)'))).kind, 'committed');
  assert.equal((await phone.runner.run(ChangePreferences({ confirmSound: true }))).kind, 'committed');
  await phone.sync();
  const { page, seat } = await visit(t, phone, { signedIn: false });
  await page.waitForFunction(() => window.replica().state === 'anon');
  await page.evaluate(async () => {
    const gym = window.gym();
    await gym.createExercise({ id: 'ex_sledpush', name: 'Sled Push', pattern: 'press', equipment: 'machine' });
    await gym.renameExercise('bench-press', 'Bench (browser)');
    await gym.savePreferences({ units: 'lb' });
  });
  seat.signedIn = true;
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  const { dialog, said } = await question(page);
  assert.deepEqual(said, {
    lead: 'This browser has 2 movements and your settings from before you signed in. Your account already has training.',
    items: [['2 movements', 'Bench (browser) · Sled Push'], ['your settings']],
    note: 'Add them, or discard them from this browser.',
    answers: ['Cancel sign-in', 'Discard', 'Add'],
  });
  await shoot(page, 'wd9.1-movements-1440');
  await dialog.getByRole('button', { name: 'Discard', exact: true }).click();
  const confirm = page.getByRole('dialog', { name: 'Discard 2 movements and your settings?', exact: true });
  await confirm.getByRole('button', { name: 'Discard', exact: true }).click();
  await confirm.waitFor({ state: 'detached' });
  await page.waitForFunction(() => window.replica().state === 'bound');
  await phone.sync();
  assert.deepEqual({
    names: phone.runner.read(Exercise.scope, (read) => ['bench-press', 'ex_sledpush'].map((id) => new Catalogue(read).find(new Id(id, Exercise))?.name ?? null)),
    settings: phone.drawn(Preferences).map((prefs) => prefs.fields()),
    decision: await events(page, 'gym_signin_decision'),
    issues: await page.evaluate(() => window.issues ?? []),
  }, {
    names: ['Bench (account)', null], settings: [{ units: 'kg', confirmHaptic: true, confirmSound: true }],
    decision: [{ step: 'shown', count_bucket: '2-5' }, { step: 'discard', count_bucket: '2-5' }], issues: [],
  });
});

test('Chromium: a workout discarded signed out never comes back: the sign-in counts its changes, and after Add the account’s refusal of its start saves nothing and says nothing', async (t) => {
  const phone = await account(t, { open: true });
  const { page, seat } = await visit(t, phone, { signedIn: false, hash: '#/gym/log' });
  await page.waitForFunction(() => window.replica().state === 'anon');
  await page.evaluate(async (now) => {
    await window.logWorkout({ id: 'gonework01', startedAt: now - 5 * 60_000, sets: [{ exerciseId: 'bench-press', weightKg: 60, reps: 8, completedAt: now - 4 * 60_000 }] });
    await window.gym().holdDeath('session', 'gonework01');
  }, Date.now());
  seat.signedIn = true;
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  const { dialog, said } = await question(page);
  assert.deepEqual([said.lead, said.items], ['This browser has 3 changes from before you signed in. Your account already has training.', [['3 changes']]]);
  await dialog.getByRole('button', { name: 'Add', exact: true }).click();
  await page.waitForFunction(() => window.replica().state === 'bound');
  await page.waitForFunction(() => window.notices().length === 1 && window.notices()[0].dismissed === true);
  await page.locator('.gym-day-band .gym-col-routine', { hasText: 'Free session' }).first().waitFor();
  assert.deepEqual({
    toast: await page.locator('.gym-toast-slot').innerText(),
    saved: await page.evaluate(() => window.saved()),
    copies: await page.locator('.gym-browser-copies').count(),
    recovery: await events(page, 'gym_recovery'),
    issues: await page.evaluate(() => window.issues ?? []),
  }, { toast: '', saved: null, copies: 0, recovery: [], issues: [] });
});
