// Coach in the roadmap room, in Chromium, at the corners of its screens: the band of a turn that writes more than once and
// beside a held delete, focus and keys as Coach's own views change, what assistive technology is told, the frame and the
// address as the window and the browser's history move, History across two tabs, and what a reader's Coach says. The
// room is `coachRoomHost.js`'s, the AI service played.

import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { boardColumns } from '../browserFixture.js';
import { DESK, PHONE, TREE, ask, log, play, settled, startCoachRoom, told } from './coachRoomHost.js';

const room = await startCoachRoom();
after(() => room.stop());

const TABLET = { viewport: { width: 800, height: 900 }, reducedMotion: 'reduce', timezoneId: 'UTC' };

const answered = (page, words) => page.locator('.st-coach-bubble--coach', { hasText: words }).first().waitFor();
const mark = (nodeId) => ({ name: 'set_progress', input: { treeId: TREE, nodeId, status: 'complete' } });
const done = async (page) => (await boardColumns(page)).find((column) => column.startsWith('done'));
const band = (page, words) => page.locator('.st-board-toast', { hasText: words });
const at = (page) => page.evaluate(() => ({ hash: location.hash, coach: history.state?.roadmapCoach ?? null }));
// Where focus is: in Coach by its control's name, in the band, on the page's body, or outside by its class.
const focus = (page) => page.evaluate(() => {
  const element = document.activeElement;
  if (element === document.body) return 'the body';
  const name = element.getAttribute('aria-label') ?? element.innerText?.trim() ?? element.className;
  return element.closest('.st-coach') ? `Coach: ${name || element.className}` : element.closest('.st-board-toast') ? `the band: ${name}` : `outside: ${name}`;
});

test('a turn that writes twice stands as one band that counts its changes, and its Undo takes back every one, each receipt then reading Undone', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('[data-room-action="coach"]').click();
  await play(page, { calls: [mark('bowline'), mark('wind')] }, { text: 'Both marked.' });
  await ask(page, 'mark two steps done');
  await answered(page, 'Both marked.');
  await settled(page);
  await band(page, '2 changes made').waitFor();
  const marked = { log: await log(page), band: await page.locator('.st-board-toast').innerText(), done: await done(page), offered: await page.evaluate(() => window.pageCoach().getSnapshot().writes.length) };
  await band(page, '2 changes made').getByRole('button', { name: 'Undo', exact: true }).click();
  await band(page, 'Undone').waitFor();
  await page.waitForFunction(() => document.querySelectorAll('.st-coach-receipt').length === 2 && [...document.querySelectorAll('.st-coach-receipt')].every((receipt) => receipt.innerText === 'Undone'));
  assert.deepEqual({ marked, undone: { log: await log(page), done: await done(page), undo: await page.getByRole('button', { name: 'Undo', exact: true }).count(),
    offered: await page.evaluate(() => window.pageCoach().getSnapshot().writes.length) },
  events: await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_coach_write_undone').map(({ props }) => props)), issues: await page.evaluate(() => window.issues), failures: page.failures }, {
    marked: { log: ['mark two steps done', 'Both marked. | Marked done · Tie a bowline | Marked done · Read the wind | Read Learn to sail · 8 steps · your progress'], band: '2 changes made\nUndo',
      done: 'done: Read the wind, Tie a bowline, Choose a sailing course, Name the boat parts, Rig the boat', offered: 2 },
    undone: { log: ['mark two steps done', 'Both marked. | Undone | Undone | Read Learn to sail · 8 steps · your progress'],
      done: 'done: Choose a sailing course, Name the boat parts, Rig the boat', undo: 0, offered: 0 },
    events: [{ ability: 'set_progress', outcome: 'undone' }, { ability: 'set_progress', outcome: 'undone' }], issues: [], failures: [],
  });
});

test('one band counts a turn\'s writes of every kind, a mark, a rename and a new step, and its Undo takes all three back', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('[data-room-action="coach"]').click();
  await play(page, { calls: [mark('bowline'), { name: 'update_node', input: { treeId: TREE, nodeId: 'wind', label: 'Read the breeze' } },
    { name: 'create_node', input: { treeId: TREE, label: 'Reef the main', prerequisites: ['dock'] } }] }, { text: 'All three done.' });
  await ask(page, 'three changes');
  await answered(page, 'All three done.');
  await settled(page);
  await band(page, '3 changes made').waitFor();
  const made = { receipts: await page.locator('.st-coach-receipt').allInnerTexts(), columns: await boardColumns(page) };
  await band(page, '3 changes made').getByRole('button', { name: 'Undo', exact: true }).click();
  await band(page, 'Undone').waitFor();
  await page.waitForFunction(() => [...document.querySelectorAll('.st-coach-receipt')].every((receipt) => receipt.innerText === 'Undone'));
  assert.deepEqual({ made, undone: { receipts: await page.locator('.st-coach-receipt').allInnerTexts(), columns: await boardColumns(page) },
    issues: await page.evaluate(() => window.issues), failures: page.failures }, {
    made: { receipts: ['Marked done · Tie a bowline', 'Renamed · Read the breeze', 'Step added · Reef the main · needs Leave the…'],
      columns: ['locked: Leave the dock, Sail a triangle, Reef the main, Sail solo', 'upNext: Read the breeze', 'done: Tie a bowline, Choose a sailing course, Name the boat parts, Rig the boat'] },
    undone: { receipts: ['Undone', 'Undone', 'Undone'],
      columns: ['locked: Leave the dock, Sail a triangle, Sail solo', 'upNext: Read the wind, Tie a bowline', 'done: Choose a sailing course, Name the boat parts, Rig the boat'] },
    issues: [], failures: [],
  });
});

test('Coach\'s band waits for a band that holds a delete: the delete keeps its Undo while a write lands, and Coach\'s band stands with its own once that one has left', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('[data-room-action="coach"]').click();
  await play(page, { calls: [mark('bowline')], pause: true }, { text: 'Marked.' });
  await ask(page, 'mark Tie a bowline done');
  await page.waitForFunction(() => typeof window.aiResume === 'function');
  await page.locator('.st-board-card[data-step-id="solo"]').focus();
  await page.keyboard.press('Delete');
  await band(page, 'Undo').waitFor();
  const held = await page.locator('.st-board-toast').innerText();
  await page.evaluate(() => window.aiResume());
  await answered(page, 'Marked.');
  await settled(page);
  await page.waitForFunction(() => document.querySelector('[data-column="done"] [data-step-id="bowline"]') !== null);
  const beside = { band: await page.locator('.st-board-toast').innerText(), receipts: await page.locator('.st-coach-receipt').allInnerTexts(), done: await done(page),
    solo: await page.locator('.st-board-card[data-step-id="solo"]').count() };
  await page.locator('.st-board-toast').getByRole('button', { name: 'Undo', exact: true }).click();
  await band(page, 'Marked done').waitFor();
  const after = { band: await page.locator('.st-board-toast').innerText(), solo: await page.locator('.st-board-card[data-step-id="solo"]').count() };
  await band(page, 'Marked done').getByRole('button', { name: 'Undo', exact: true }).click();
  await band(page, 'Undone').waitFor();
  assert.deepEqual({ held, beside, after, done: await done(page), issues: await page.evaluate(() => window.issues), failures: page.failures }, {
    held: 'Sail solo deleted\nUndo',
    beside: { band: 'Sail solo deleted\nUndo', receipts: ['Marked done · Tie a bowline'], done: 'done: Tie a bowline, Choose a sailing course, Name the boat parts, Rig the boat', solo: 0 },
    after: { band: 'Marked done · Tie a bowline\nUndo', solo: 1 },
    done: 'done: Choose a sailing course, Name the boat parts, Rig the boat', issues: [], failures: [],
  });
});

test('focus goes into History and into What Coach Read as each takes the conversation\'s place, stays in the list as a row is deleted, and Esc closes Coach from each, docked and as a sheet', async (t) => {
  const seen = {};
  for (const [name, options] of [['docked', DESK], ['sheet', TABLET]]) {
    const page = await room.ownersRoom(t, options);
    const coach = page.locator('.st-coach');
    const open = async () => {
      await page.keyboard.press('Meta+k');
      await coach.waitFor();
    };
    const escapes = async () => {
      await page.keyboard.press('Escape');
      await coach.waitFor({ state: 'detached' });
    };
    await open();
    await play(page, { text: 'An answer.' });
    await ask(page, 'a question');
    await answered(page, 'An answer.');
    await settled(page);
    await coach.locator('.st-coach-read').focus();
    await page.keyboard.press('Enter');
    await coach.locator('.st-coach-title', { hasText: 'What Coach read' }).waitFor();
    const inRead = await focus(page);
    await escapes();
    await open();
    await coach.getByRole('button', { name: 'History', exact: true }).focus();
    await page.keyboard.press('Enter');
    await coach.locator('.st-coach-row').first().waitFor();
    const inHistory = await focus(page);
    await page.keyboard.press('Enter');
    await coach.locator('.st-coach-input').waitFor();
    const backInChat = await focus(page);
    await coach.getByRole('button', { name: 'History', exact: true }).click();
    await coach.getByRole('button', { name: 'Delete conversation', exact: true }).click();
    await band(page, 'Conversation deleted').waitFor();
    await coach.locator('.st-coach-row').waitFor({ state: 'detached' });
    const afterDelete = await page.evaluate(() => document.activeElement.matches('.st-coach-scroll--list'));
    await escapes();
    seen[name] = { inRead, inHistory, backInChat, afterDelete, failures: page.failures };
    await page.close();
  }
  const each = { inRead: 'Coach: Back', inHistory: 'Coach: Back', backInChat: 'Coach: Ask about your roadmap', afterDelete: true, failures: [] };
  assert.deepEqual(seen, { docked: each, sheet: each });
});

test('the log is busy while a turn runs and still once it ends; one control chooses a photo; a notice appears inside a status that stood before it', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('[data-room-action="coach"]').click();
  const panel = page.getByRole('complementary', { name: 'Coach', exact: true });
  await panel.waitFor();
  const logged = panel.getByRole('log');
  const fresh = { busy: await logged.getAttribute('aria-busy'), photo: await panel.getByRole('button', { name: /photo/i }).evaluateAll((all) => all.map((each) => each.getAttribute('aria-label'))),
    picker: await panel.locator('input[type="file"]').evaluate((input) => ({ hidden: input.hidden, label: input.getAttribute('aria-label') })),
    status: await panel.getByRole('status').evaluateAll((all) => all.map((each) => each.innerText)) };
  await play(page, { chunks: ['First part. ', 'Second part.'], pause: true });
  await ask(page, 'a long one');
  await answered(page, 'First part.');
  const running = await logged.getAttribute('aria-busy');
  await page.evaluate(() => window.aiResume());
  await answered(page, 'Second part.');
  await settled(page);
  const ended = await logged.getAttribute('aria-busy');
  await page.evaluate(() => window.pageCoach().publish({ refusal: { state: 'did-not-answer' } }));
  await panel.locator('.st-coach-notice').waitFor();
  const noticed = await panel.getByRole('status').evaluateAll((all) => all.map((each) => each.innerText.replace(/\n+/g, ' | ')));
  assert.deepEqual({ fresh, running, ended, noticed, failures: page.failures }, {
    fresh: { busy: 'false', photo: ['Add photo'], picker: { hidden: true, label: null }, status: [''] },
    running: 'true', ended: 'false', noticed: ['Coach didn’t answer. Try again in a moment. | Try again'], failures: [],
  });
});

test('a turn whose replies run out in reads says under its question that Coach couldn\'t finish, and the open field asks again', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('[data-room-action="coach"]').click();
  const panel = page.getByRole('complementary', { name: 'Coach', exact: true });
  await panel.waitFor();
  await play(page, ...Array.from({ length: 11 }, () => ({ calls: [{ name: 'list_trees', input: {} }] })));
  await ask(page, 'Is my plan sound?');
  await panel.locator('.st-coach-line', { hasText: 'Coach couldn’t finish.' }).waitFor();
  await settled(page);
  const ranOut = { log: await log(page), notices: await panel.locator('.st-coach-notice').count(), field: await panel.locator('.st-coach-input').isEnabled() };

  await play(page, { text: 'It is.' });
  await ask(page, 'Is my plan sound?');
  await answered(page, 'It is.');
  assert.deepEqual({ ranOut, failures: page.failures }, {
    ranOut: { log: ['Is my plan sound?', 'Coach couldn’t finish. Ask again. | Read Learn to sail · 8 steps · your progress'], notices: 0, field: true }, failures: [],
  });
});

test('the Enter that commits an input method\'s composition asks nothing, in the shape WebKit gives it, and the next Enter asks', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('[data-room-action="coach"]').click();
  const field = page.locator('.st-coach-input');
  await field.fill('日本語');
  await field.evaluate((input) => {
    input.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true, data: '日本語' }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', keyCode: 229, which: 229, bubbles: true, cancelable: true, isComposing: false }));
  });
  const committed = { asked: await page.evaluate(() => window.aiAsked.length), log: (await log(page)).length, draft: await field.inputValue() };
  await play(page, { text: 'An answer.' });
  await page.keyboard.press('Enter');
  await answered(page, 'An answer.');
  await settled(page);
  assert.deepEqual({ committed, asked: await page.evaluate(() => window.aiAsked.length), failures: page.failures },
    { committed: { asked: 0, log: 1, draft: '日本語' }, asked: 1, failures: [] });
});

test('where Coach is not on, Enter asks first: Not now leaves the question in the field with the focus and asks the AI service nothing; Turn on asks it with no second press', async (t) => {
  const page = await room.ownersRoom(t, DESK, { coach: 'unasked' });
  await page.locator('[data-room-action="coach"]').click();
  await ask(page, 'Where do I start?');
  const dialog = page.getByRole('dialog', { name: 'Turn on Coach?' });
  await dialog.waitFor();
  const asking = { said: await dialog.innerText(), focus: await page.evaluate(() => document.activeElement.innerText) };

  await dialog.getByRole('button', { name: 'Not now', exact: true }).click();
  await dialog.waitFor({ state: 'detached' });
  const putOff = { draft: await page.locator('.st-coach-input').inputValue(), focus: await focus(page), log: await log(page),
    asked: await page.evaluate(() => window.aiAsked.length) };

  await play(page, { text: 'Start with the course.' });
  await page.keyboard.press('Enter');
  await dialog.getByRole('button', { name: 'Turn on', exact: true }).click();
  await answered(page, 'Start with the course.');
  await settled(page);
  assert.deepEqual({ asking, putOff, log: await log(page), told: await told(page, 'ai_consent'), doors: room.host.aiDoors, failures: page.failures }, {
    asking: {
      said: 'Turn on Coach?\n\nIt works with an AI service we use. Everything else works without it.\n\nCoach\n'
        + 'Chats and photos, with the roadmap, log or notes they’re about\nPrivacy policy\nNot now\nTurn on',
      focus: 'Turn on Coach?',
    },
    putOff: { draft: 'Where do I start?', focus: 'Coach: Ask about your roadmap', asked: 0,
      log: ['Hi, I’m Coach. I know Learn to sail — every step, and where you are on it.'] },
    log: ['Where do I start?', 'Start with the course. | Read Learn to sail · 8 steps · your progress'],
    told: [
      'ai_consent_shown {"feature":"coach"}',
      'ai_consent_answered {"feature":"coach","answer":"not_now"}',
      'ai_consent_shown {"feature":"coach"}',
      'ai_consent_answered {"feature":"coach","answer":"turn_on"}',
      'ai_consent_changed {"feature":"coach","to":"on","where":"ask"}',
    ],
    doors: [],
    failures: [],
  });
});

test('⌘K with a step\'s menu open closes the menu as it opens Coach', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('.st-board-card-title', { hasText: 'Read the wind' }).click();
  await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
  await page.locator('.st-step-menu > button').click();
  await page.getByRole('menu').waitFor();
  await page.keyboard.press('Meta+k');
  await page.getByRole('complementary', { name: 'Coach', exact: true }).waitFor();
  await page.getByRole('menu').waitFor({ state: 'detached' });
  assert.deepEqual({ focus: await focus(page), step: await page.getByRole('article', { name: 'Read the wind', exact: true }).count(), failures: page.failures },
    { focus: 'Coach: Ask about your roadmap', step: 1, failures: [] });
});

test('over a sheet Tab goes round Coach and the band, reaching the band\'s Undo and nothing of the room or its Shell', async (t) => {
  const page = await room.ownersRoom(t, TABLET);
  await page.evaluate(() => {
    const stand = document.createElement('button');
    stand.textContent = 'Shell head';
    document.querySelector('.wm-head').append(stand);
  });
  await page.keyboard.press('Meta+k');
  const sheet = page.getByRole('dialog', { name: 'Coach', exact: true });
  await sheet.waitFor();
  await play(page, { calls: [mark('bowline')] }, { text: 'Marked.' });
  await ask(page, 'mark Tie a bowline done');
  await answered(page, 'Marked.');
  await settled(page);
  await band(page, 'Marked done').waitFor();
  await sheet.locator('.st-coach-input').focus();
  const forward = [];
  for (let press = 0; press < 9; press += 1) {
    await page.keyboard.press('Tab');
    forward.push(await focus(page));
  }
  await sheet.locator('.st-coach-input').focus();
  const backward = [];
  for (let press = 0; press < 5; press += 1) {
    await page.keyboard.press('Shift+Tab');
    backward.push(await focus(page));
  }
  assert.deepEqual({ forward, backward, failures: page.failures }, {
    forward: ['the band: Undo', 'Coach: History', 'Coach: Close', 'Coach: Read Learn to sail · 8 steps · your progress', 'Coach: Add photo', 'Coach: Ask about your roadmap', 'the band: Undo', 'Coach: History', 'Coach: Close'],
    backward: ['Coach: Add photo', 'Coach: Read Learn to sail · 8 steps · your progress', 'Coach: Close', 'Coach: History', 'the band: Undo'],
    failures: [],
  });
});

test('the frame and the address keep step as the window changes: a sheet narrowed to a page takes the page\'s address and leaves by the browser\'s Back; a page widened to a panel leaves it, and a step link then opens beside Coach', async (t) => {
  const page = await room.ownersRoom(t, TABLET);
  await page.keyboard.press('Meta+k');
  await page.locator('.st-coach--sheet').waitFor();
  const sheet = await at(page);
  await page.setViewportSize({ width: 700, height: 900 });
  await page.locator('.st-coach--page').waitFor();
  await page.waitForFunction(() => location.hash.endsWith('/coach'));
  const narrowed = await at(page);
  await page.goBack();
  await page.locator('.st-coach').waitFor({ state: 'detached' });
  const left = { ...await at(page), frames: await page.locator('.st-coach').count() };

  const phone = await room.ownersRoom(t, PHONE);
  await phone.locator('[data-room-actions-more]:visible').click();
  await phone.getByRole('menuitem', { name: 'Coach', exact: true }).click();
  await phone.locator('.st-coach--page').waitFor();
  await play(phone, { text: 'Start with [Read the wind](?step=wind).' });
  await ask(phone, 'next');
  await answered(phone, 'Start with');
  await settled(phone);
  await phone.setViewportSize({ width: 1440, height: 900 });
  const panel = phone.locator('.st-coach--docked');
  await panel.waitFor();
  await phone.waitForFunction(() => !location.hash.includes('/coach'));
  const widened = { ...await at(phone), log: await log(phone) };
  await panel.getByRole('button', { name: 'Read the wind', exact: true }).click();
  await phone.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
  const beside = { hash: (await at(phone)).hash, coach: await panel.count() };

  assert.deepEqual({ sheet, narrowed, left, widened, beside, failures: [page.failures, phone.failures] }, {
    sheet: { hash: `#/app/${TREE}`, coach: null }, narrowed: { hash: `#/app/${TREE}/coach`, coach: { pushed: true } }, left: { hash: `#/app/${TREE}`, coach: null, frames: 0 },
    widened: { hash: `#/app/${TREE}`, coach: null, log: ['next', 'Start with Read the wind. | Read Learn to sail · 8 steps · your progress'] },
    beside: { hash: `#/app/${TREE}?step=wind`, coach: 1 }, failures: [[], []],
  });
});

test('on a phone the browser\'s Forward onto the page tells it opened; a step opened from the page labels its Back for Coach, which returns to the page; and closing a step opened from a page about a step leaves that page\'s step as it was', async (t) => {
  const page = await room.ownersRoom(t, PHONE);
  const coachPage = page.locator('.st-coach--page');
  await page.locator('[data-room-actions-more]:visible').click();
  await page.getByRole('menuitem', { name: 'Coach', exact: true }).click();
  await coachPage.waitFor();
  await page.goBack();
  await coachPage.waitFor({ state: 'detached' });
  await page.goForward();
  await coachPage.waitFor();
  await play(page, { text: 'Start with [Read the wind](?step=wind).' });
  await ask(page, 'next');
  await answered(page, 'Start with');
  await settled(page);
  await coachPage.getByRole('button', { name: 'Read the wind', exact: true }).click();
  const step = page.getByRole('article', { name: 'Read the wind', exact: true });
  await step.waitFor();
  const back = await page.locator('.st-step-back').evaluate((button) => ({ label: button.getAttribute('aria-label'), words: button.innerText.trim() }));
  await page.locator('.st-step-back').click();
  await coachPage.waitFor();
  const returned = (await at(page)).hash;

  const about = await room.open(page.context(), { account: 'u_owner', address: `#/app/${TREE}/coach?step=wind` });
  await about.locator('.st-coach--page').waitFor();
  await play(about, { text: 'First [Tie a bowline](?step=bowline).' });
  await ask(about, 'what before it?');
  await answered(about, 'First');
  await settled(about);
  await about.locator('.st-coach--page').getByRole('button', { name: 'Tie a bowline', exact: true }).click();
  const other = about.getByRole('article', { name: 'Tie a bowline', exact: true });
  await other.waitFor();
  await about.locator('.st-step-bar').getByRole('button', { name: 'Close', exact: true }).click();
  await about.locator('.st-coach--page').waitFor();
  const closed = { hash: (await at(about)).hash, scope: await about.locator('.st-coach-scope').innerText() };

  assert.deepEqual({ back, returned, closed, events: await told(page, 'roadmap_coach_opened'), failures: [page.failures, about.failures] }, {
    back: { label: 'Back to Coach', words: 'Coach' }, returned: `#/app/${TREE}/coach`,
    closed: { hash: `#/app/${TREE}/coach?step=wind`, scope: 'About Read the wind' },
    events: ['roadmap_coach_opened {"entry":"more","frame":"page"}', 'roadmap_coach_opened {"entry":"traverse","frame":"page"}', 'roadmap_coach_opened {"entry":"traverse","frame":"page"}'],
    failures: [[], []],
  });
});

test('a link to a Coach page about a step the room does not hold asks about the roadmap; opened in a wide window it docks and leaves the page\'s address', async (t) => {
  const first = await room.ownersRoom(t, PHONE);
  await first.close();
  const page = await room.open(first.context(), { account: 'u_owner', address: `#/app/${TREE}/coach?step=nowhere` });
  const coachPage = page.locator('.st-coach--page');
  await coachPage.waitFor();
  const fresh = { scope: await coachPage.locator('.st-coach-scope').innerText(), questions: await coachPage.locator('.st-coach-suggestion').allInnerTexts() };
  await play(page, { text: 'An answer.' });
  await ask(page, 'a question');
  await answered(page, 'An answer.');
  await settled(page);
  const asked = { scope: await coachPage.locator('.st-coach-scope').innerText(), notices: await coachPage.locator('.st-coach-notice').count(),
    fault: await page.evaluate(() => window.pageCoach().getSnapshot().fault) };

  const wide = await room.browser.newContext(DESK);
  t.after(() => wide.close());
  const desk = await room.open(wide, { account: 'u_owner', address: `#/app/${TREE}/coach` });
  await desk.locator('.st-coach--docked').waitFor();
  await desk.waitForFunction(() => !location.hash.includes('/coach'));
  const docked = { ...await at(desk), events: await told(desk, 'roadmap_coach_opened') };

  assert.deepEqual({ fresh, asked, docked, failures: [page.failures, desk.failures] }, {
    fresh: { scope: 'Learn to sail', questions: ['What should I do next?', 'Is my plan realistic?', 'What am I missing?'] },
    asked: { scope: 'Learn to sail', notices: 0, fault: null },
    docked: { hash: `#/app/${TREE}`, coach: null, events: ['roadmap_coach_opened {"entry":"link","frame":"docked"}'] },
    failures: [[], []],
  });
});

test('History says a filter left nothing, refuses in every tab the delete of a conversation still answering, says a delete the store failed, and tells each of them, its opening and What Coach Read\'s', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('[data-room-action="coach"]').click();
  const panel = page.getByRole('complementary', { name: 'Coach', exact: true });
  await panel.waitFor();
  await play(page, { text: 'This one.' });
  await page.evaluate(async () => {
    const coach = window.pageCoach();
    await coach.send({ question: 'Which roadmap first?', about: { treeId: null } });
    while (coach.running) await coach.running.done;
  });
  await panel.getByRole('button', { name: 'History', exact: true }).click();
  await panel.locator('.st-coach-row').first().waitFor();
  await panel.getByRole('combobox', { name: 'Roadmap', exact: true }).selectOption(TREE);
  const filtered = { rows: await panel.locator('.st-coach-row').count(), says: await panel.locator('.st-coach-rows-foot').innerText() };
  await panel.getByRole('combobox', { name: 'Roadmap', exact: true }).selectOption('');
  await panel.getByRole('button', { name: 'Back', exact: true }).click();

  await play(page, { chunks: ['Half an answer, ', 'and the rest.'], pause: true });
  await ask(page, 'held in the first tab');
  await answered(page, 'Half an answer');
  const other = await room.open(page.context(), { account: 'u_owner' });
  await other.locator('[data-room-action="coach"]').click();
  const there = other.getByRole('complementary', { name: 'Coach', exact: true });
  await there.getByRole('button', { name: 'History', exact: true }).click();
  const answering = there.locator('.st-coach-row', { hasText: 'held in the first tab' });
  await answering.getByRole('button', { name: 'Delete conversation', exact: true }).click();
  await band(other, 'still answering').waitFor();
  const refused = { band: await other.locator('.st-board-toast').innerText(), rows: await there.locator('.st-coach-row').count() };
  await page.evaluate(() => window.aiResume());
  await answered(page, 'and the rest.');
  await settled(page);
  const whole = (await log(page)).at(-1);

  await other.evaluate(() => {
    const coach = window.pageCoach();
    const records = coach.records.bind(coach);
    window.failStore = (fails) => { coach.records = fails ? () => Object.assign(Object.create(records()), { act: async () => { throw new Error('the store is closed'); } }) : records; };
    window.failStore(true);
  });
  await answering.getByRole('button', { name: 'Delete conversation', exact: true }).click();
  await band(other, 'Couldn’t delete the conversation').waitFor();
  const failed = { rows: await there.locator('.st-coach-row').count(), issues: await other.evaluate(() => window.issues) };
  await other.evaluate(() => window.failStore(false));
  await answering.getByRole('button', { name: 'Delete conversation', exact: true }).click();
  await band(other, 'Conversation deleted').waitFor();
  const deleted = await there.locator('.st-coach-row').count();
  await band(other, 'Conversation deleted').getByRole('button', { name: 'Undo', exact: true }).click();
  await answering.waitFor();
  await answering.locator('.st-coach-row-open').click();
  await other.locator('.st-coach-read').click();
  await there.locator('.st-coach-title', { hasText: 'What Coach read' }).waitFor();

  assert.deepEqual({ filtered, refused, whole, failed, deleted, events: (await told(other, 'roadmap_coach_')).filter((event) => !event.startsWith('roadmap_coach_opened')),
    failures: [page.failures, other.failures] }, {
    filtered: { rows: 0, says: 'No conversations about Learn to sail.' },
    refused: { band: 'That conversation is still answering. Delete it once it finishes.', rows: 2 },
    whole: 'Half an answer, and the rest. | Read Learn to sail · 8 steps · your progress',
    failed: { rows: 2, issues: ['roadmap-coach-turn'] }, deleted: 1,
    events: ['roadmap_coach_history_opened', 'roadmap_coach_conversation_deleted {"outcome":"answering"}', 'roadmap_coach_conversation_deleted {"outcome":"failed"}',
      'roadmap_coach_conversation_deleted {"outcome":"deleted"}', 'roadmap_coach_conversation_deleted {"outcome":"undone"}', 'roadmap_coach_read_opened'],
    failures: [[], []],
  });
});

test('a reader\'s Coach about a step offers no question that asks for a change, and its running line names the roadmap as not theirs', async (t) => {
  const owners = await room.ownersRoom(t);
  await owners.close();
  const context = await room.browser.newContext(DESK);
  t.after(() => context.close());
  // The link is loaded over the reader's open room: the step it names opens beside the docked Coach and covers the row.
  const page = await room.open(context, { account: 'u_reader', address: `#/t/${TREE}` });
  const link = new URL(page.url());
  link.searchParams.set('link', '1');
  link.hash = `#/t/${TREE}/coach?step=wind`;
  await page.goto(link.href);
  const panel = page.getByRole('complementary', { name: 'Coach', exact: true });
  await panel.waitFor();
  const scope = await panel.locator('.st-coach-scope').innerText();
  const questions = await panel.locator('.st-coach-suggestion').allInnerTexts();
  // Each round waits to be answered: the line is the last call's the turn began, its read of the roadmap first.
  const lines = [];
  const heldAfter = async (ability) => {
    await page.waitForFunction((calling) => typeof window.aiResume === 'function' && window.pageCoach().getSnapshot().calling === calling, ability);
    lines.push(await panel.locator('.st-coach-input').getAttribute('placeholder'));
    await page.evaluate(() => {
      const resume = window.aiResume;
      window.aiResume = null;
      resume();
    });
  };
  await play(page, { calls: [{ name: 'find_nodes', input: { treeId: TREE, query: 'wind' } }], pause: true }, { calls: [{ name: 'get_diagnostics', input: { treeId: TREE } }], pause: true },
    { chunks: ['An ', 'answer.'], pause: true });
  await ask(page, 'a question');
  await heldAfter('get_tree');
  await heldAfter('find_nodes');
  await heldAfter('get_diagnostics');
  await answered(page, 'An answer.');
  await settled(page);
  assert.deepEqual({ scope, questions, lines, failures: page.failures }, {
    scope: 'About Read the wind · Read-only', questions: ['How do I start?', 'What does it unlock?'], lines: ['Reading this roadmap…', 'Searching this roadmap…', 'Checking this roadmap…'], failures: [],
  });
});

test('the head offers no ✦ before the room has read its roadmap, and ⌘K pressed then, on a fresh load, opens Coach once it has, told once', async (t) => {
  const owners = await room.ownersRoom(t);
  await owners.waitForFunction(() => !window.engine.device.activeReplica.outbox.some((entry) => entry.state !== 'acked'), null, { timeout: 20000 });
  // A browser that holds nothing of the account's: its first pull is slow, so the room's row stands before its roadmap.
  const context = await room.browser.newContext(DESK);
  t.after(() => context.close());
  const page = await context.newPage();
  page.failures = [];
  page.on('pageerror', (error) => page.failures.push(error.message));
  await page.route('**/roadmap/v1/sync/pull', async (route) => {
    await new Promise((later) => setTimeout(later, 2500));
    await route.continue();
  });
  await page.goto(`${room.origin}/room?account=u_owner&theme=dark#/app/${TREE}`);
  await page.locator('.st-roadmap-identity').waitFor();
  const pressed = await page.evaluate(() => ({ cards: document.querySelectorAll('.st-board-card').length, doors: document.querySelectorAll('.wm-head [data-room-action]').length }));
  await page.keyboard.press('Meta+k');
  await page.getByRole('complementary', { name: 'Coach', exact: true }).waitFor();
  assert.deepEqual({ pressed, cards: await page.locator('.st-board-card').count(), door: await page.locator('[data-room-action="coach"]').count(),
    events: await told(page, 'roadmap_coach_opened'), failures: page.failures }, {
    pressed: { cards: 0, doors: 0 }, cards: 8, door: 1, events: ['roadmap_coach_opened {"entry":"key","frame":"docked"}'], failures: [],
  });
});

test('while this page\'s Coach marks a step, the room says nothing of that mark as it arrives, and still says a mark another device made', async (t) => {
  const page = await room.ownersRoom(t);
  const context = await room.browser.newContext(DESK);
  t.after(() => context.close());
  const second = await room.open(context, { account: 'u_owner' });
  await page.locator('[data-room-action="coach"]').click();
  await play(page, { calls: [mark('wind')] }, { chunks: ['Marked. ', 'And more words.'], pause: true });
  await ask(page, 'Mark the wind step done');
  await page.waitForFunction(() => window.pageCoach().getSnapshot().calling === 'set_progress' && typeof window.aiResume === 'function');
  await band(page, 'Marked done').waitFor();
  const own = await page.locator('.st-board-toast').allInnerTexts();
  // The receipt's band leaves; the turn still answers when another device marks a step.
  await band(page, 'Marked done').waitFor({ state: 'detached', timeout: 15000 });
  await second.evaluate((tree) => window.engine.commit('self/overlay/' + tree, [{ op: 'write', t: 'progress', id: 'bowline', f: { mark: { status: 'complete', outOfOrder: false } } }]), TREE);
  await second.waitForFunction(() => !window.engine.device.activeReplica.outbox.some((entry) => entry.state !== 'acked'), null, { timeout: 20000 });
  await page.waitForFunction(() => {
    window.engine.kickPull();
    return document.querySelector('.st-board-toast') !== null;
  }, null, { polling: 500 });
  const elsewhere = { bands: await page.locator('.st-board-toast').allInnerTexts(), calling: await page.evaluate(() => window.pageCoach().getSnapshot().calling), done: await done(page) };
  await page.evaluate(() => window.aiResume());
  await settled(page);
  assert.deepEqual({ own, elsewhere, failures: page.failures }, {
    own: ['Marked done · Read the wind\nUndo'],
    elsewhere: { bands: ['Tie a bowline done'], calling: 'set_progress', done: 'done: Tie a bowline, Read the wind, Choose a sailing course, Name the boat parts, Rig the boat' },
    failures: [],
  });
});
