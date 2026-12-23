// The web's Journal Talk against the stack web_talk_stack.py runs (README, "The web"): Chromium on the built app, its fake
// microphone playing the stack's speech. Each case begins at the control listener with an account of its own and names the
// events it must cause, which the stack judges after the run with the money and the logs. Every wait is bounded; the
// screenshots and report.json, which hold no word, go to the shots folder.
import assert from 'node:assert/strict';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';

const { chromium } = createRequire(new URL('../../web/package.json', import.meta.url))('playwright');

const SERVER = process.env.WM_TALK_E2E_SERVER;
const CONTROL = process.env.WM_TALK_E2E_CONTROL;
const SESSION = process.env.WM_TALK_E2E_SESSION;
const SPEECH = process.env.WM_TALK_E2E_SPEECH;
const SHOTS = process.env.WM_TALK_E2E_SHOTS;
const JOURNAL = JSON.parse(readFileSync(new URL('../../packages/api-contract/journal/sync/journal.registry.json', import.meta.url), 'utf8'));
const MORNING = 'Morning written on the other device.';
const TYPED = ' Typed later on the other device.';
mkdirSync(SHOTS, { recursive: true });

const report = { timings: {}, checks: [], pageErrors: [] };
const log = (line) => console.log(`[${new Date().toISOString().slice(11, 23)}] ${line}`);
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const check = (name, detail = {}) => { report.checks.push({ name, ...detail }); log(`PASS ${name}`); };
// An assertion on the page's words that names what failed and never the words.
const holds = (condition, what) => { if (!condition) throw new Error(what); };

async function control(path, body) {
  const response = await fetch(CONTROL + path, { method: 'POST', headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body ?? {}), signal: AbortSignal.timeout(90_000) });
  if (!response.ok) throw new Error(`control ${path} answered ${response.status}`);
  return response.json();
}

async function state(name) {
  const response = await fetch(`${CONTROL}/case/${name}/state`, { signal: AbortSignal.timeout(10_000) });
  const answered = await response.json();
  return { ...answered, passage: answered.sessions.flatMap((session) => session.settled).join(' ') };
}

async function until(what, holds, ms = 30_000) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (await holds()) return;
    await pause(100);
  }
  throw new Error(`${what}: not within ${ms} ms`);
}

// A take's events as the page names them (web/OBSERVABILITY.md): it started, opened slow or quick, then ended by `cause` with
// how it was pressed, its bridges and failed reads, and what else `ended` names.
const take = ({ open = 'slow', pressed = 'tap', ...ended }) => [{ name: 'journal_talk_started', open },
  { name: 'journal_talk_ended', pressed, open, bridges: 0, reads_failed: 0, ...ended }];

// A case begun with the events and the Sentry reports it must cause, and finished once the page has posted as many events as it
// names: a browser closed sooner drops the events it still holds.
const named = new Map();

async function begin(name, events, { allowance = 'funded', reports = [] } = {}) {
  await control(`/case/${name}/begin`, { allowance, events, reports });
  named.set(name, events.length);
  const { token } = JSON.parse(readFileSync(SESSION, 'utf8'));

  await answerAiService(token, 'talk', 'on');
  await answerAiService(token, 'echoes', 'off');
  return token;
}

// The account's answer to one of the web's AI questions, given before its page opens, so the room asks nothing.
async function answerAiService(token, feature, answer) {
  const response = await fetch(`${SERVER}/v1/me/ai-services/${feature}`, { method: 'PUT', signal: AbortSignal.timeout(10_000),
    headers: { 'content-type': 'application/json', authorization: `Bearer ${token}` },
    body: JSON.stringify({ answer, answeredAt: Date.now() }) });
  if (!response.ok) throw new Error(`the answer for ${feature} was refused with ${response.status}`);
}

const account = () => JSON.parse(readFileSync(SESSION, 'utf8')).account;

async function finish(name, context) {
  await until(`the ${name} case’s events at the intake`, async () => {
    const response = await fetch(`${CONTROL}/case/${name}/events`, { signal: AbortSignal.timeout(10_000) });
    return (await response.json()).length >= named.get(name);
  });
  await context.close();
}

// A browser profile signed in as the case's account. What the page cannot see is counted on it: the screen wake locks it
// asks for and lets go, and each microphone stream the browser hands it; `__gated` holds the browser's answer to the
// microphone's question until `__open` is called. The page's Sentry envelopes go to the stack's origin, which reads them.
async function contextFor(browser, token) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  await context.addCookies([{ name: 'wm_session', value: token, url: SERVER, httpOnly: true, sameSite: 'Lax' }]);
  await context.addInitScript(() => {
    globalThis.__wake = { requested: 0, released: 0 };
    globalThis.__streams = [];
    const wakeLock = globalThis.navigator?.wakeLock;
    if (wakeLock) {
      const request = wakeLock.request.bind(wakeLock);
      wakeLock.request = async (type) => {
        const sentinel = await request(type);
        globalThis.__wake.requested += 1;
        sentinel.addEventListener('release', () => { globalThis.__wake.released += 1; });
        return sentinel;
      };
    }
    const media = globalThis.navigator?.mediaDevices;
    if (media) {
      const ask = media.getUserMedia.bind(media);
      media.getUserMedia = async (constraints) => {
        if (globalThis.__gated) await new Promise((resolve) => { globalThis.__open = resolve; });
        const stream = await ask(constraints);
        globalThis.__streams.push(stream);
        return stream;
      };
    }
  });
  await context.route((url) => /^\/api\/\d+\/envelope\/?$/.test(url.pathname), async (route) => {
    await fetch(`${SERVER}/api/1/envelope/`, { method: 'POST', body: route.request().postDataBuffer(), signal: AbortSignal.timeout(10_000) });
    await route.fulfill({ status: 200, body: '{}' });
  });
  return context;
}

// The journal open in a new tab. A tab that leads pulls the account's journal, and the room is pressed once that pull has
// answered; a second tab follows the leader and pulls nothing itself.
async function room(context, { leads = true } = {}) {
  const page = await context.newPage();
  page.on('pageerror', (error) => report.pageErrors.push(String(error?.message ?? error).slice(0, 160)));
  const pulled = leads ? page.waitForResponse((response) => response.url().includes('/journal/v1/sync/pull') && response.ok(), { timeout: 30_000 }) : null;
  await page.goto(`${SERVER}/app/journal`);
  await field(page).waitFor({ timeout: 30_000 });
  await pulled;
  return page;
}

const field = (page) => page.getByRole('textbox', { name: 'Write today' });
const NARROW = { width: 390, height: 844 };
const DESKTOP = { width: 1440, height: 900 };
// A screenshot at the desktop's width and at 390, named for the board it matches.
async function shots(page, name) {
  await page.screenshot({ path: `${SHOTS}/${name}-desktop.png` });
  await page.setViewportSize(NARROW);
  await pause(300);
  await page.screenshot({ path: `${SHOTS}/${name}-narrow.png` });
  await page.setViewportSize(DESKTOP);
  await pause(300);
}
const talk = (page) => page.getByRole('button', { name: 'Talk', exact: true });
const stop = (page) => page.getByRole('button', { name: /^Stop/ });
const line = (page, name) => page.getByRole('img', { name });

const today = (page) => page.evaluate(() => {
  const now = new Date();
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
});

// The words of a day's page as journal's service holds them, none where the account has no such page: the case's account read
// whole by sync, as a new device reads it, past whatever the case has the browser's own requests do.
async function serverWords(day) {
  const { token } = JSON.parse(readFileSync(SESSION, 'utf8'));
  const response = await fetch(`${SERVER}/journal/v1/sync/pull`, { method: 'POST', signal: AbortSignal.timeout(10_000),
    headers: { 'content-type': 'application/json', authorization: `Bearer ${token}`, 'sync-schema': String(JOURNAL.version) },
    body: JSON.stringify({ scopes: [{ scope: 'self/journal', cursor: null }] }) });
  if (!response.ok) throw new Error(`the journal's pull answered ${response.status}`);

  const { pages: [journal] } = await response.json();
  return journal.rows.find((row) => row.t === 'page' && row.id === day)?.x?.body?.text ?? '';
}

const saved = (day, words) => until('the page on the server', async () => (await serverWords(day)) === words);

const tracks = (page) => page.evaluate(() => globalThis.__streams.flatMap((stream) => stream.getTracks().map((track) => track.readyState)));

// A tab killed as a crash kills it: no handler of the page runs. The renderer may die before it answers.
async function kill(context, page) {
  const session = await context.newCDPSession(page);
  await Promise.race([session.send('Page.crash').catch(() => {}), pause(2_000)]);
  await page.close();
}

// A take whose words arrive while the microphone speaks and settle at its pauses, a second tab shown it running elsewhere, a
// live connection cut and bridged, Stop, the page saved on the server, Undo, and a second take Escape ends.
async function takeCase(browser) {
  const token = await begin('take', [
    ...take({ cause: 'person', bridges: 1, bridge_1: 'transport' }), { name: 'journal_talk_undone', outcome: 'removed' },
    ...take({ open: 'quick', cause: 'person' })]);
  const context = await contextFor(browser, token);
  const page = await room(context);
  const day = await today(page);
  holds((await field(page).inputValue()) === '', 'the page starts empty');

  const pressed = Date.now();
  await talk(page).click();
  await line(page, 'Listening').waitFor({ timeout: 30_000 });
  report.timings.pressToListening = Date.now() - pressed;
  await until('a word arriving unsettled', () => page.evaluate(() => (document.querySelector('.journal-talk-unsettled')?.textContent ?? '').trim().length > 0));
  report.timings.pressToFirstUnsettledWord = Date.now() - pressed;
  holds((await field(page).inputValue()) === '', 'arriving words stay out of the field');
  await page.screenshot({ path: `${SHOTS}/take-1-words-arriving.png` });
  check('words appear while the microphone sends audio, drawn apart from the field');

  await until('the first turn settling into the field', async () => (await field(page).inputValue()).trim().length > 0);
  report.timings.pressToFirstSettled = Date.now() - pressed;
  assert.equal(await field(page).evaluate((element) => element.readOnly), true);
  assert.deepEqual(await page.evaluate(() => ({ ...globalThis.__wake })), { requested: 1, released: 0 });
  check('a turn settles into the field at the pause, the field takes no typing and the screen is kept awake');

  const other = await room(context, { leads: false });
  await other.getByText('Talk is running in another tab').waitFor({ timeout: 15_000 });
  assert.equal(await field(other).evaluate((element) => element.readOnly), true);
  await other.screenshot({ path: `${SHOTS}/take-2-second-tab.png` });
  await other.close();
  check('a second tab shows the take running elsewhere and takes no typing');

  const before = (await field(page).inputValue()).length;
  const cut = Date.now();
  await control('/fault/cut');
  await until('a new session after the cut', async () => (await state('take')).sessions.length === 2);
  report.timings.cutToNewSession = Date.now() - cut;
  await until('the cut session read and a turn settled after the cut', async () => {
    const now = await state('take');
    return now.results >= 1 && now.sessions[1].settled.length >= 1;
  });
  await until('the field holding every settled sentence', async () => (await field(page).inputValue()) === (await state('take')).passage);
  holds((await field(page).inputValue()).length > before, 'words settled after the cut');
  check('a cut live connection is bridged to a new session and the field holds every sentence settled in either, once, in order');

  await stop(page).click();
  await page.getByRole('button', { name: 'Undo', exact: true }).waitFor({ timeout: 30_000 });
  const written = await field(page).inputValue();
  holds(written === (await state('take')).passage, 'the field holds every settled sentence at Stop');
  assert.deepEqual(await page.evaluate(() => ({ ...globalThis.__wake })), { requested: 1, released: 1 });
  await page.screenshot({ path: `${SHOTS}/take-3-ended.png` });
  await saved(day, written);
  check('Stop ends the take, lets the wake lock go, offers Undo and the page is saved on the server');

  await page.getByRole('button', { name: 'Undo', exact: true }).click();
  await until('Undo emptying the field', async () => (await field(page).inputValue()) === '', 15_000);
  await until('the undone page gone from the server', async () => (await serverWords(day)) === '');
  check('Undo takes the take back, on the page and on the server');

  await talk(page).click();
  await line(page, 'Listening').waitFor({ timeout: 30_000 });
  await until('a turn of the second take settling', async () => (await field(page).inputValue()).trim().length > 0);
  await page.mouse.click(600, 600);
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Undo', exact: true }).waitFor({ timeout: 30_000 });
  await pause(1_000);
  assert.deepEqual([...new Set(await tracks(page))], ['ended']);
  check('Escape anywhere in the room ends the take as Stop does, and every microphone track has ended');

  assert.deepEqual(await control('/case/take/end'), { sessions: 3, settled: 3, open: 0, charges: 3, boundSeconds: 60 });
  await finish('take', context);
}

// A browser that blocks the microphone: the press is refused in the band and opens no session.
async function blockedCase() {
  const browser = await chromium.launch({ channel: 'chromium', args: ['--use-fake-device-for-media-stream'] });
  try {
    const token = await begin('blocked', [{ name: 'journal_talk_refused', reason: 'microphone', phase: 'before', open: 'slow' }]);
    const context = await contextFor(browser, token);
    const page = await room(context);
    await talk(page).click();
    await page.getByText('The microphone is blocked; allow it in the address bar, then press Talk.').waitFor({ timeout: 30_000 });
    await page.screenshot({ path: `${SHOTS}/blocked.png` });
    assert.deepEqual(await control('/case/blocked/end'), { sessions: 0, settled: 0, open: 0, charges: 0, boundSeconds: 60 });
    check('a blocked microphone is said in the band and opens no session');
    await finish('blocked', context);
  } finally {
    await browser.close();
  }
}

// An allowance of one LIVE_SLICE: the service ends the take once a minute of audio is heard, the take's words stay on the
// page and on the server, and the browser's standing for the account turns slow. A second press in a browser whose standing
// still says quick, as one whose allowance another device used up, opens the microphone at the press; the check refuses it with
// the same reason, the microphone closes, and no session opens.
async function allowanceCase(browser) {
  const token = await begin('allowance', [...take({ cause: 'service', code: 'subject_exhausted' }),
    { name: 'journal_talk_refused', reason: 'allowanceUsed', code: 'subject_exhausted', phase: 'before', open: 'quick' },
    { name: 'journal_talk_ended', pressed: 'tap', open: 'quick', cause: 'refused', bridges: 0, reads_failed: 0 }], { allowance: 'short' });
  const context = await contextFor(browser, token);
  const page = await room(context);
  const day = await today(page);
  await talk(page).click();
  await line(page, 'Listening').waitFor({ timeout: 30_000 });
  await until('the service ending the session', async () => {
    const now = await state('allowance');
    return now.sessions.length === 1 && now.sessions[0].closed;
  }, 120_000);
  const used = page.getByText(/^Your AI allowance is used\./);
  await used.waitFor({ timeout: 20_000 });
  const sentence = await used.textContent();
  assert.equal(await stop(page).count(), 0);
  await page.getByRole('button', { name: 'Undo', exact: true }).waitFor({ timeout: 5_000 });
  assert.deepEqual(await control('/case/allowance/end'), { sessions: 1, settled: 1, open: 0, charges: 1, boundSeconds: 60 });
  const passage = (await state('allowance')).passage;
  holds(passage.length > 0, 'the cut take settled a sentence');
  await until('the field holding the take', async () => (await field(page).inputValue()) === passage);
  await saved(day, passage);
  await page.screenshot({ path: `${SHOTS}/allowance-1-cut.png` });
  assert.deepEqual(await page.evaluate(() => JSON.parse(localStorage.getItem('journalTalkStanding'))), { account: account(), quick: false });
  check('the allowance cuts the take, the band says so, its words stay on the page and on the server, and the standing turns slow');

  await page.evaluate((id) => localStorage.setItem('journalTalkStanding', JSON.stringify({ account: id, quick: true })), account());
  const streams = (await tracks(page)).length;
  await talk(page).click();
  await page.getByRole('button', { name: 'Dismiss', exact: true }).waitFor({ timeout: 30_000 });
  assert.equal(await page.getByText(sentence, { exact: true }).count(), 1);
  assert.equal(await stop(page).count(), 0);
  holds((await tracks(page)).length > streams, 'the quick press opened the microphone');
  assert.deepEqual([...new Set(await tracks(page))], ['ended']);
  assert.equal((await state('allowance')).sessions.length, 1);
  await shots(page, 'refused-after-the-microphone-opened');
  check('a quick press the check refuses opens the microphone, closes it, says the same reason and opens no session');
  await finish('allowance', context);
}

// The tab killed while a turn's words arrive: open again, the recovery waits for this load's pull of the journal, then the page
// holds what the take had saved for as long as the service's answer is held at the origin; then that answer replaces the part
// once, and a fresh browser pulls that page from the server. The killed take tells no end of its own.
async function recoveredCase(browser) {
  const token = await begin('recovered', [{ name: 'journal_talk_started', open: 'slow' }, { name: 'journal_talk_recovery_waiting', reason: 'scope' },
    { name: 'journal_talk_recovered', cause: 'recovered', sessions: 1, answered: 1, gone: 0, written: 1 }]);
  const context = await contextFor(browser, token);
  let page = await room(context);
  const day = await today(page);
  await talk(page).click();
  await line(page, 'Listening').waitFor({ timeout: 30_000 });
  await until('a turn settled and words of the next arriving', async () => {
    const now = await state('recovered');
    return now.sessions.length === 1 && now.sessions[0].settled.length > 0 && now.sessions[0].arriving.length > 0;
  });
  const first = (await state('recovered')).passage;
  await saved(day, first);
  await control('/fault/hold');
  await kill(context, page);
  await until('the service settling the session the tab left', async () => (await state('recovered')).sessions.every((session) => session.closed));
  const kept = await state('recovered');
  holds(kept.passage.startsWith(first) && kept.passage.length > first.length, 'the service kept more than the tab saved');

  page = await room(context);
  assert.equal(await stop(page).count(), 0);
  await until('the page holding the saved part', async () => (await field(page).inputValue()) === first, 10_000);
  await control('/fault/clear');
  await until('the page holding the service’s answer', async () => (await field(page).inputValue()) === kept.passage);
  await saved(day, kept.passage);
  assert.equal(await stop(page).count(), 0);
  assert.deepEqual(await tracks(page), []);
  assert.deepEqual(await control('/case/recovered/end'), { sessions: 1, settled: 1, open: 0, charges: 1, boundSeconds: 60 });
  check('a killed tab’s take is recovered from the service once the tab opens again, and no microphone opens');

  const fresh = await contextFor(browser, token);
  const elsewhere = await room(fresh);
  await until('a fresh browser holding the recovered page', async () => (await field(elsewhere).inputValue()) === kept.passage, 15_000);
  check('a fresh browser pulls the recovered page');
  await fresh.close();
  await finish('recovered', context);
}

// The tab killed mid-turn, the page typed on in another browser, then the tab opened again while its sync is slow: the
// recovery reads nothing until this load's pull of the journal has landed. Then it reads the service's answer and, the page
// no longer the one its mark was saved with, writes nothing (§5.6): the other browser's typing survives.
async function staleCase(browser) {
  const token = await begin('stale', [{ name: 'journal_talk_started', open: 'slow' }, { name: 'journal_talk_recovery_waiting', reason: 'scope' },
    { name: 'journal_talk_recovered', cause: 'recovered', sessions: 1, answered: 1, gone: 0, written: 0 }]);
  const context = await contextFor(browser, token);
  let page = await room(context);
  const day = await today(page);
  await talk(page).click();
  await line(page, 'Listening').waitFor({ timeout: 30_000 });
  await until('a turn settled and words of the next arriving', async () => {
    const now = await state('stale');
    return now.sessions.length === 1 && now.sessions[0].settled.length > 0 && now.sessions[0].arriving.length > 0;
  });
  const first = (await state('stale')).passage;
  await saved(day, first);
  await kill(context, page);
  await until('the service settling the session the tab left', async () => (await state('stale')).sessions.every((session) => session.closed));
  holds((await state('stale')).passage.length > first.length, 'the service kept more than the tab saved');

  const other = await contextFor(browser, token);
  const typing = await room(other);
  await until('the other browser holding the take’s saved part', async () => (await field(typing).inputValue()) === first, 15_000);
  await field(typing).press('End');
  await field(typing).pressSequentially(TYPED);
  await saved(day, first + TYPED);
  await other.close();

  let slow = true;
  await context.route('**/journal/v1/sync/**', async (route) => {
    if (slow) await pause(8_000);
    await route.continue();
  });
  page = await context.newPage();
  await page.goto(`${SERVER}/app/journal`);
  await field(page).waitFor({ timeout: 30_000 });
  await pause(6_000);
  holds((await serverWords(day)) === first + TYPED, 'the server holds the other browser’s typing while the pull is slow');
  assert.equal((await state('stale')).results, 0);
  check('while this load’s pull is slow, the recovery reads no result and writes nothing');
  slow = false;
  await until('the recovery reading the service’s answer', async () => (await state('stale')).results >= 1, 45_000);
  await until('the page holding the other browser’s typing', async () => (await field(page).inputValue()) === first + TYPED);
  await pause(2_000);
  holds((await field(page).inputValue()) === first + TYPED, 'the recovery leaves the page another browser changed');
  await saved(day, first + TYPED);
  assert.deepEqual(await control('/case/stale/end'), { sessions: 1, settled: 1, open: 0, charges: 1, boundSeconds: 60 });
  check('after the pull the recovery reads the answer and writes nothing over the other browser’s typing');
  await finish('stale', context);
}

// A signed-in person presses Talk as the room appears, before this browser's copy of the journal is bound to the account:
// the press waits as Connecting, never shows the sign-in door, and listens once the journal has been pulled.
async function earlyCase(browser) {
  const token = await begin('early', take({ cause: 'person' }));
  const context = await contextFor(browser, token);
  let first = true;
  await context.route('**/journal/v1/sync/hello**', async (route) => {
    if (first) {
      first = false;
      await pause(3_000);
    }
    await route.continue();
  });
  const page = await context.newPage();
  await page.goto(`${SERVER}/app/journal`);
  await talk(page).waitFor({ timeout: 30_000 });
  const pressed = Date.now();
  await talk(page).click();
  await line(page, 'Connecting').waitFor({ timeout: 5_000 });
  await page.screenshot({ path: `${SHOTS}/early-connecting.png` });
  let door = false;
  await until('Listening', async () => {
    door ||= (await page.getByRole('dialog').count()) > 0;
    return (await line(page, 'Listening').count()) > 0;
  });
  report.timings.earlyPressToListening = Date.now() - pressed;
  assert.equal(door, false);
  await until('a first turn settled', async () => (await field(page).inputValue()).trim().length > 0);
  await stop(page).click();
  await page.getByRole('button', { name: 'Undo', exact: true }).waitFor({ timeout: 30_000 });
  assert.deepEqual(await control('/case/early/end'), { sessions: 1, settled: 1, open: 0, charges: 1, boundSeconds: 60 });
  check('a press before the copy is bound waits as Connecting, shows no door, and listens once the journal is pulled');
  await finish('early', context);
}

// A browser that comes back to the journal after another browser wrote today's page: its own copy holds the page as it was.
// A press while this load's pull is held waits as Connecting and opens no session; once the pull lands the take writes after
// the other browser's words.
async function returningCase(browser) {
  const token = await begin('returning', take({ cause: 'person' }));
  const context = await contextFor(browser, token);
  const visit = await room(context);
  const day = await today(visit);
  holds((await field(visit).inputValue()) === '', 'the first visit finds the page empty');
  await visit.close();

  const other = await contextFor(browser, token);
  const morning = await room(other);
  await field(morning).fill(MORNING);
  await saved(day, MORNING);
  await other.close();

  let release = null;
  const held = new Promise((resolve) => { release = resolve; });
  await context.route('**/journal/v1/sync/pull**', async (route) => {
    await held;
    await route.continue();
  });
  const page = await context.newPage();
  await page.goto(`${SERVER}/app/journal`);
  await talk(page).waitFor({ timeout: 30_000 });
  holds((await field(page).inputValue()) === '', 'the returning browser shows its own copy of the page');
  await talk(page).click();
  await line(page, 'Connecting').waitFor({ timeout: 5_000 });
  await pause(5_000);
  assert.equal(await line(page, 'Connecting').count(), 1);
  assert.equal(await line(page, 'Listening').count(), 0);
  assert.equal((await state('returning')).sessions.length, 0);
  await page.screenshot({ path: `${SHOTS}/returning-connecting.png` });
  check('a press while this load’s pull is held waits as Connecting and opens no session');

  release();
  await line(page, 'Listening').waitFor({ timeout: 30_000 });
  await until('a first turn settled after the other browser’s words', async () => {
    const now = await field(page).inputValue();
    return now.startsWith(MORNING) && now.length > MORNING.length;
  });
  await stop(page).click();
  await page.getByRole('button', { name: 'Undo', exact: true }).waitFor({ timeout: 30_000 });
  const passage = (await state('returning')).passage;
  await until('the field holding the morning and the take', async () => (await field(page).inputValue()) === `${MORNING}\n\n${passage}`);
  await saved(day, `${MORNING}\n\n${passage}`);
  assert.deepEqual(await control('/case/returning/end'), { sessions: 1, settled: 1, open: 0, charges: 1, boundSeconds: 60 });
  check('once the pull lands the take writes after the other browser’s words, on the page and on the server');
  await finish('returning', context);
}

// A second tab of a browser whose first holds the journal open, leading and idle, followed live with no pull due: its press
// listens within seconds, the leader having pulled the journal for the tab once it started. Then a third tab is left leading
// when the first two close, and its press listens too.
async function tabsCase(browser) {
  const token = await begin('tabs', [...take({ cause: 'person' }), ...take({ open: 'quick', cause: 'person' })]);
  const context = await contextFor(browser, token);
  const first = await room(context);
  await pause(3_000);

  const second = await room(context, { leads: false });
  const pressed = Date.now();
  await talk(second).click();
  await line(second, 'Listening').waitFor({ timeout: 5_000 });
  report.timings.secondTabPressToListening = Date.now() - pressed;
  await until('a turn settling in the second tab', async () => (await field(second).inputValue()).trim().length > 0);
  await stop(second).click();
  await second.getByRole('button', { name: 'Undo', exact: true }).waitFor({ timeout: 30_000 });
  check('a second tab beside an idle leading tab listens within seconds of its press');

  const third = await room(context, { leads: false });
  await first.close();
  await second.close();
  await pause(1_000);
  const again = Date.now();
  await talk(third).click();
  await line(third, 'Listening').waitFor({ timeout: 5_000 });
  report.timings.leftLeaderPressToListening = Date.now() - again;
  await until('a turn settling in the third tab', async () => (await field(third).inputValue()).split('\n\n').length > 1);
  await stop(third).click();
  await third.getByRole('button', { name: 'Undo', exact: true }).waitFor({ timeout: 30_000 });
  assert.deepEqual(await control('/case/tabs/end'), { sessions: 2, settled: 2, open: 0, charges: 2, boundSeconds: 60 });
  check('a tab left leading when the others close listens within seconds of its press');
  await finish('tabs', context);
}

// Stop while the browser asks for the microphone: the stream it hands over afterwards is stopped at once, and the press
// opens no session.
async function askingCase(browser) {
  const token = await begin('asking', [{ name: 'journal_talk_cancelled', step: 'asking' }]);
  const context = await contextFor(browser, token);
  const page = await room(context);
  await page.evaluate(() => { globalThis.__gated = true; });
  await talk(page).click();
  await until('the page asking the browser', () => page.evaluate(() => typeof globalThis.__open === 'function'));
  await line(page, 'Waiting for the microphone').waitFor({ timeout: 5_000 });
  await stop(page).click();
  await talk(page).waitFor({ timeout: 10_000 });
  await page.evaluate(() => globalThis.__open());
  await until('the browser handing the stream over', async () => (await tracks(page)).length > 0, 10_000);
  await pause(1_000);
  assert.deepEqual([...new Set(await tracks(page))], ['ended']);
  assert.deepEqual(await control('/case/asking/end'), { sessions: 0, settled: 0, open: 0, charges: 0, boundSeconds: 60 });
  check('a microphone the browser hands over after Stop is stopped at once, and the press opens no session');
  await finish('asking', context);
}

// The press a person makes (D-6, D-7), at the desktop's width and at 390: the room at rest; a first press, slow, connecting while its
// door is held and listening once it has started; then quick presses, whose microphone opens at the touch, before any session:
// one held and raised to the lock, which runs on hands-free with Stop in Talk's place; one held at 390 and raised to the lock;
// and one held and let go, which ends the take.
async function pressCase(browser) {
  const token = await begin('press', [...take({ cause: 'person' }), ...take({ open: 'quick', pressed: 'lock', cause: 'person' }),
    ...take({ open: 'quick', pressed: 'lock', cause: 'person' }), ...take({ open: 'quick', pressed: 'hold', cause: 'person' }),
    ...take({ open: 'quick', cause: 'person' })]);
  const context = await contextFor(browser, token);
  const page = await room(context);
  await shots(page, 'at-rest');

  await control('/fault/silence');
  await talk(page).click();
  await line(page, 'Connecting').waitFor({ timeout: 10_000 });
  await stop(page).waitFor({ timeout: 5_000 });
  await shots(page, 'slow-connecting');
  await control('/fault/clear');
  await line(page, 'Listening').waitFor({ timeout: 30_000 });
  await until('a first turn settled', async () => (await field(page).inputValue()).trim().length > 0);
  await shots(page, 'listening');
  await stop(page).click();
  await page.getByRole('button', { name: 'Undo', exact: true }).waitFor({ timeout: 30_000 });
  check('a first press opens slow: Connecting while its door is held, then Listening, and Stop ends it');

  // A hold on Talk: the pointer down at its centre, still past HOLD_MIN, then raised.
  const held = async () => {
    const box = await talk(page).boundingBox();
    const at = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    await page.mouse.move(at.x, at.y);
    await page.mouse.down();
    await page.locator('.journal-talk-lock').waitFor({ timeout: 5_000 });
    return at;
  };
  const parts = async () => (await field(page).inputValue()).split('\n\n').length;
  const first = await parts();
  const sessions = (await state('press')).sessions.length;
  await control('/fault/silence');
  const touched = Date.now();
  const at = await held();
  await line(page, 'Listening').waitFor({ timeout: 2_000 });
  report.timings.quickTouchToListening = Date.now() - touched;
  assert.equal((await state('press')).sessions.length, sessions);
  holds((await tracks(page)).filter((track) => track === 'live').length === 1, 'the quick press opened the microphone at the touch');
  assert.equal(await page.getByRole('button', { name: 'Talk', exact: true, pressed: true }).count(), 1);
  await page.screenshot({ path: `${SHOTS}/hold-with-lock-desktop.png` });
  await page.mouse.move(at.x, at.y - 27, { steps: 4 });
  await page.screenshot({ path: `${SHOTS}/hold-rising-desktop.png` });
  await page.mouse.move(at.x, at.y - 60, { steps: 4 });
  await page.locator('.journal-talk-lock.is-locked').waitFor({ timeout: 2_000 });
  await page.screenshot({ path: `${SHOTS}/hold-locked-desktop.png` });
  await page.mouse.up();
  await stop(page).waitFor({ timeout: 2_000 });
  await control('/fault/clear');
  await until('a turn of the locked take settling', async () => (await parts()) > first);
  await shots(page, 'locked');
  await stop(page).click();
  await page.getByRole('button', { name: 'Undo', exact: true }).waitFor({ timeout: 30_000 });
  check('a quick press opens the microphone at the touch, before any session; a hold raised 54 px locks and runs on with Stop');

  const written = await parts();
  await page.setViewportSize(NARROW);
  await pause(300);
  const narrow = await held();
  await page.screenshot({ path: `${SHOTS}/hold-with-lock-narrow.png` });
  await page.mouse.move(narrow.x, narrow.y - 27, { steps: 4 });
  await page.screenshot({ path: `${SHOTS}/hold-rising-narrow.png` });
  await page.mouse.move(narrow.x, narrow.y - 60, { steps: 4 });
  await page.locator('.journal-talk-lock.is-locked').waitFor({ timeout: 2_000 });
  await page.screenshot({ path: `${SHOTS}/hold-locked-narrow.png` });
  await page.mouse.up();
  await stop(page).waitFor({ timeout: 2_000 });
  await until('a turn of the narrow take settling', async () => (await parts()) > written);
  await stop(page).click();
  await page.getByRole('button', { name: 'Undo', exact: true }).waitFor({ timeout: 30_000 });
  await page.setViewportSize(DESKTOP);
  await pause(300);
  check('at 390 a hold raised to the lock locks too');

  const before = await parts();
  await held();
  await until('a turn of the held take settling', async () => (await parts()) > before);
  await page.mouse.up();
  await page.getByRole('button', { name: 'Undo', exact: true }).waitFor({ timeout: 30_000 });
  assert.equal(await stop(page).count(), 0);
  await pause(1_000);
  assert.deepEqual([...new Set(await tracks(page))], ['ended']);
  check('a hold let go ends its take as Stop does, and every microphone track has ended');

  const keyed = await parts();
  await talk(page).focus();
  await page.keyboard.press('Enter');
  await stop(page).waitFor({ timeout: 5_000 });
  assert.equal(await page.locator('.journal-talk-lock').count(), 0);
  await until('a turn of the keyed take settling', async () => (await parts()) > keyed);
  await page.keyboard.press('Enter');
  await page.getByRole('button', { name: 'Undo', exact: true }).waitFor({ timeout: 30_000 });
  check('a key presses Talk as a tap with no lock, and the same key ends it on Stop, which keeps the focus');
  assert.deepEqual(await control('/case/press/end'), { sessions: 5, settled: 5, open: 0, charges: 5, boundSeconds: 60 });
  await finish('press', context);
}

const CASES = { take: takeCase, blocked: blockedCase, allowance: allowanceCase, recovered: recoveredCase, stale: staleCase,
  early: earlyCase, returning: returningCase, tabs: tabsCase, asking: askingCase, press: pressCase };
const browser = await chromium.launch({ channel: 'chromium', args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream',
  `--use-file-for-fake-audio-capture=${SPEECH}`, '--autoplay-policy=no-user-gesture-required'] });
const failed = [];
try {
  for (const name of process.env.WM_TALK_E2E_CASES.split(' ')) {
    log(`case ${name}`);
    try {
      await CASES[name](browser);
    } catch (error) {
      failed.push(name);
      report.checks.push({ name, failure: String(error?.message ?? error).slice(0, 300) });
      log(`FAIL ${name}: ${String(error?.message ?? error).slice(0, 300)}`);
    }
  }
} finally {
  await browser.close();
  writeFileSync(`${SHOTS}/report.json`, JSON.stringify(report, null, 1));
}
process.exit(failed.length ? 1 : 0);
