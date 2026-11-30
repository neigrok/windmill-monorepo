// Coach's page on a phone, in Chromium, on the room that reads the device's copy with Coach switched on: the page takes an
// address of its own on the room's, through the shell's navigation, and each Back returns to where the page was opened.

import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { TREE, startCoachRoom } from './coachRoomHost.js';

const room = await startCoachRoom();
after(() => room.stop());

const PHONE = { viewport: { width: 390, height: 844 }, reducedMotion: 'reduce', hasTouch: true, timezoneId: 'UTC' };

// A context of the test's with the owner's room open in it, the roadmap planted.
async function ownersRoom(t) {
  room.reset();
  const context = await room.browser.newContext(PHONE);
  t.after(() => context.close());
  return room.open(context, { account: 'u_owner', seed: true });
}

const play = (page, ...rounds) => page.evaluate((played) => { window.aiRounds.push(...played); }, rounds);
const coachEvents = (page) => page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_coach_opened').map(({ name, props }) => `${name} ${JSON.stringify(props)}`));
const log = (page) => page.locator('.st-coach-log > li').evaluateAll((messages) => messages.map((message) => message.innerText.replace(/\n+/g, ' | ')));

test('below 744 Coach is a page pushed at the room\'s address plus /coach, from the roadmap sheet and from a step\'s menu; the room stays mounted beneath, a step an answer names opens in place, and Back returns to where each was opened', async (t) => {
  const page = await ownersRoom(t);
  const at = () => page.evaluate(() => ({ hash: location.hash, state: history.state }));
  const roomEntry = await at();
  await page.locator('.st-roadmap-title-button').click();
  await page.getByRole('dialog').getByRole('button', { name: 'Coach', exact: true }).click();
  const coachPage = page.locator('.st-coach--page');
  await coachPage.waitFor();
  const pushed = await at();
  const beneath = { mounted: await page.locator('.st-root .st-roadmap-identity').count(), inert: await page.locator('.st-product-canvas').evaluate((element) => element.inert),
    hint: await coachPage.locator('.st-coach-hint').count(), scope: await coachPage.locator('.st-coach-scope').innerText() };

  await play(page, { text: 'Start with [Read the wind](?step=wind).' });
  await coachPage.getByRole('button', { name: 'What should I do next?' }).click();
  await coachPage.locator('.st-coach-read').waitFor();
  await coachPage.getByRole('button', { name: 'Read the wind', exact: true }).click();
  await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
  const onStep = { hash: (await at()).hash, pages: await coachPage.count() };
  await page.goBack();
  await coachPage.waitFor();
  const returned = { hash: (await at()).hash, kept: await log(page) };
  await coachPage.getByRole('button', { name: 'Back', exact: true }).click();
  await coachPage.waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.activeElement.matches('.st-roadmap-title-button'));
  const closed = await at();

  await page.locator('.st-board-card-title', { hasText: 'Read the wind' }).click();
  await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
  await page.locator('.st-board-step-menu > button').click();
  await page.getByRole('menuitem', { name: 'Ask Coach', exact: true }).click();
  await coachPage.waitFor();
  const aboutStep = { hash: (await at()).hash, scope: await coachPage.locator('.st-coach-scope').innerText(), steps: await page.getByRole('article', { name: 'Read the wind', exact: true }).count() };
  await coachPage.getByRole('button', { name: 'Back', exact: true }).click();
  await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();

  assert.deepEqual({ pushed, beneath, onStep, returned, closed, aboutStep, backOnStep: (await at()).hash, events: await coachEvents(page), failures: page.failures }, {
    pushed: { hash: `#/app/${TREE}/coach`, state: { ...roomEntry.state, windmillHistory: { chain: roomEntry.state.windmillHistory.chain, position: 1, entryId: pushed.state.windmillHistory.entryId },
      roadmapCoach: { pushed: true } } },
    beneath: { mounted: 1, inert: true, hint: 0, scope: 'Learn to sail' },
    onStep: { hash: `#/app/${TREE}?step=wind`, pages: 0 },
    returned: { hash: `#/app/${TREE}/coach`, kept: ['What should I do next?', 'Start with Read the wind. | Read Learn to sail · 8 steps · your progress'] },
    closed: roomEntry,
    aboutStep: { hash: `#/app/${TREE}/coach?step=wind`, scope: 'About Read the wind', steps: 0 },
    backOnStep: `#/app/${TREE}?step=wind`,
    events: ['roadmap_coach_opened {"entry":"sheet","frame":"page"}', 'roadmap_coach_opened {"entry":"traverse","frame":"page"}', 'roadmap_coach_opened {"entry":"step","frame":"page"}'],
    failures: [],
  });
  assert.notEqual(pushed.state.windmillHistory.entryId, roomEntry.state.windmillHistory.entryId);
});

test('a link to a Coach page about a step opens the page over its room, and its Back leaves the address for the step it is about', async (t) => {
  const first = await ownersRoom(t);
  await first.close();
  const page = await room.open(first.context(), { account: 'u_owner', address: `#/app/${TREE}/coach?step=wind` });
  const coachPage = page.locator('.st-coach--page');
  await coachPage.waitFor();
  const linked = { scope: await coachPage.locator('.st-coach-scope').innerText(), questions: await coachPage.locator('.st-coach-suggestion').allInnerTexts(),
    steps: await page.getByRole('article', { name: 'Read the wind', exact: true }).count() };
  await coachPage.getByRole('button', { name: 'Back', exact: true }).click();
  await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
  assert.deepEqual({ linked, left: await page.evaluate(() => ({ hash: location.hash, coach: history.state.roadmapCoach ?? null, entries: history.length })),
    events: await coachEvents(page), failures: page.failures }, {
    linked: { scope: 'About Read the wind', questions: ['How do I start?', 'Split this step', 'What does it unlock?'], steps: 0 },
    left: { hash: `#/app/${TREE}?step=wind`, coach: null, entries: await page.evaluate(() => history.length) },
    events: ['roadmap_coach_opened {"entry":"link","frame":"page"}'], failures: [],
  });
});
