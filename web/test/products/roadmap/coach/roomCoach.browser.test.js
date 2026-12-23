// Coach in the roadmap room, in Chromium, on the room that reads the device's copy: the room is reached through roadmap's
// route table, its engine syncs with the reference server, and the AI service is played. Each test is one of the
// screens' promises: the doors, the docked panel and the sheet, a streamed answer, a direct write with its receipt and
// Undo, a reader's Coach, History, the signed-out seat, the notices and the events. The phone's page and its address
// are `coachPage.browser.test.js`'s.

import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { boardColumns } from '../browserFixture.js';
import { DESK, TREE, ask, log, play, settled, startCoachRoom, told } from './coachRoomHost.js';

const room = await startCoachRoom();
after(() => room.stop());

const PIXEL = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');

const coachEvents = async (page) => (await told(page, 'roadmap_coach')).filter((event) => !/^roadmap_coach_(turn|ability)\b/.test(event));
const focused = (page) => page.evaluate(() => {
  const element = document.activeElement;
  return element.matches('[data-room-action="coach"]') ? 'the Coach button' : element.hasAttribute('data-room-actions-more') ? 'More' : element.getAttribute('aria-label') ?? element.className;
});
const answered = (page, words) => page.locator('.st-coach-bubble--coach', { hasText: words }).waitFor();

test('in a 1440 window the head\'s ✦, ⌘K and a step page\'s Ask Coach each open the panel docked beside the room, which lays out in the 1024 left; Esc and Close Coach close it and focus returns to what opened it', async (t) => {
  const page = await room.ownersRoom(t);
  const width = () => page.locator('.wm-room').evaluate((element) => element.getBoundingClientRect().width);
  const before = { room: await width(), folded: await page.locator('.st-roadmap-identity--folded').count() };

  await page.locator('[data-room-action="coach"]').click();
  const panel = page.getByRole('complementary', { name: 'Coach', exact: true });
  await panel.waitFor();
  const docked = { room: await width(), panel: (await panel.boundingBox()).width, folded: await page.locator('.st-roadmap-identity--folded').count(), focus: await focused(page),
    scope: await panel.locator('.st-coach-scope').innerText(), tooltips: await page.locator('.st-roadmap-identity').getByText('Coach', { exact: true }).count() };
  await page.keyboard.press('Escape');
  await panel.waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.activeElement.matches('[data-room-action="coach"]'));
  const afterEsc = { room: await width(), focus: await focused(page) };

  await page.locator('.st-board-card[data-step-id="wind"]').focus();
  await page.keyboard.press('Meta+k');
  await panel.waitFor();
  assert.equal(await panel.getByRole('button', { name: 'Close', exact: true }).count(), 0);
  await panel.getByRole('button', { name: 'Close Coach', exact: true }).click();
  await panel.waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.activeElement.dataset.stepId === 'wind');

  await page.locator('.st-board-card-title', { hasText: 'Read the wind' }).click();
  await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
  await page.locator('.st-step-ask-coach').click();
  await panel.waitFor();
  const aboutStep = { scope: await panel.locator('.st-coach-scope').innerText(), placeholder: await panel.locator('.st-coach-input').getAttribute('placeholder'),
    greeting: await log(page), questions: await panel.locator('.st-coach-suggestion').allInnerTexts(),
    rail: await page.locator('aside.st-step-coach').count(), step: await page.getByRole('article', { name: 'Read the wind', exact: true }).count(),
    centred: await page.locator('.st-step-title').evaluate((title) => Math.round(title.getBoundingClientRect().left)) };
  await page.keyboard.press('Control+k');
  await page.keyboard.press('Escape');
  await panel.waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.activeElement.matches('.st-step-ask-coach'));

  assert.deepEqual({ before, docked, afterEsc, aboutStep, events: await coachEvents(page), failures: page.failures }, {
    before: { room: 1440, folded: 0 },
    docked: { room: 1024, panel: 416, folded: 1, focus: 'Ask about your roadmap', scope: 'Learn to sail', tooltips: 0 },
    afterEsc: { room: 1440, focus: 'the Coach button' },
    aboutStep: { scope: 'About Read the wind', placeholder: 'Ask about this step', greeting: ['Read the wind is up next. Leave the dock waits on it.'],
      questions: ['How do I start?', 'Split this step', 'What does it unlock?'], rail: 0, step: 1, centred: (1024 - 576) / 2 },
    events: ['roadmap_coach_opened {"entry":"head","frame":"docked"}', 'roadmap_coach_opened {"entry":"key","frame":"docked"}', 'roadmap_coach_opened {"entry":"step","frame":"docked"}'],
    failures: [],
  });
});

test('from 744 to 1159 Coach is a bottom sheet over the room, opened from the head\'s ✦, with the room beneath inert; the frame follows the window', async (t) => {
  const page = await room.ownersRoom(t, { ...DESK, viewport: { width: 800, height: 900 } });
  await page.locator('[data-room-action="coach"]').click();
  const sheet = page.getByRole('dialog', { name: 'Coach', exact: true });
  await sheet.waitFor();
  const tablet = { room: await page.locator('.wm-room').evaluate((element) => element.getBoundingClientRect().width),
    beneath: await page.locator('.st-product-canvas').evaluate((element) => element.inert), hint: await sheet.locator('.st-coach-hint').innerText() };
  await page.setViewportSize({ width: 1159, height: 900 });
  const wide = await page.getByRole('dialog', { name: 'Coach', exact: true }).count();
  await page.setViewportSize({ width: 1160, height: 900 });
  await page.getByRole('complementary', { name: 'Coach', exact: true }).waitFor();
  const docked = { beneath: await page.locator('.st-product-canvas').evaluate((element) => element.inert), sheets: await page.getByRole('dialog', { name: 'Coach', exact: true }).count() };
  await page.setViewportSize({ width: 800, height: 900 });
  await sheet.waitFor();
  await page.keyboard.press('Escape');
  await sheet.waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.activeElement.matches('[data-room-action="coach"]'));
  assert.deepEqual({ tablet, wide, docked, beneath: await page.locator('.st-product-canvas').evaluate((element) => element.inert),
    events: await coachEvents(page), failures: page.failures }, {
    tablet: { room: 800, beneath: true, hint: '⌘K opens Coach · Enter asks · Shift-Enter for a new line' }, wide: 1, docked: { beneath: false, sheets: 0 }, beneath: false,
    events: ['roadmap_coach_opened {"entry":"head","frame":"sheet"}'], failures: [],
  });
});

test('Coach docks in a window of 1160 or wider and the room lays out for the width it keeps: 864 and its tablet layout at 1280, 744 and tablet at 1160, 1024 and the folded desktop at 1440, 1280 and the full desktop at 1696; at 1159 Coach is the bottom sheet over the whole room, and closed the room has its window back and focus is on the head\'s ✦', async (t) => {
  const page = await room.ownersRoom(t, { ...DESK, viewport: { width: 1280, height: 900 } });
  // What the room measures and wears: its script's band on the row and the Board's columns, and its style sheets' on the minimap.
  const laidOut = async (width) => {
    if (width) await page.setViewportSize({ width, height: 900 });
    await page.evaluate(() => new Promise((painted) => { requestAnimationFrame(() => requestAnimationFrame(painted)); }));
    return page.evaluate(() => {
      const identity = document.querySelector('.st-roadmap-identity');
      const minimap = document.querySelector('.st-minimap');
      return {
        room: document.querySelector('.st-root').getBoundingClientRect().width,
        band: ['phone', 'tablet', 'desktop'].find((band) => identity.classList.contains(`st-roadmap-identity--${band}`)),
        folded: identity.classList.contains('st-roadmap-identity--folded'),
        columns: document.querySelectorAll('.st-board-columns-column').length, rails: document.querySelectorAll('.st-board-columns-rail').length,
        minimap: minimap ? getComputedStyle(minimap).display !== 'none' : null,
        coach: document.querySelector('.st-coach--docked') ? 'docked' : document.querySelector('.st-coach--sheet') ? 'sheet' : null,
      };
    });
  };
  const alone = await laidOut();
  await page.locator('[data-room-action="coach"]').click();
  await page.getByRole('complementary', { name: 'Coach', exact: true }).waitFor();
  const board = { 1280: await laidOut(), 1160: await laidOut(1160), 1159: await laidOut(1159), 1696: await laidOut(1696), 1440: await laidOut(1440) };
  // Under the Graph the Board keeps the columns it last drew, so the Graph is read by the row and the minimap alone, which M
  // turns on where the room is wide enough to draw it.
  const onGraph = ({ columns, rails, ...drawn }) => drawn;
  await page.getByRole('radio', { name: 'Graph', exact: true }).click();
  await page.locator('canvas[data-graph-focus]').focus();
  await page.keyboard.press('m');
  const graph = { 1440: onGraph(await laidOut()), 1280: onGraph(await laidOut(1280)) };
  await page.getByRole('radio', { name: 'Board', exact: true }).click();
  const boardAgain = await laidOut();
  await page.locator('.st-coach-input').focus();
  await page.keyboard.press('Escape');
  await page.getByRole('complementary', { name: 'Coach', exact: true }).waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.activeElement.matches('[data-room-action="coach"]'));
  assert.deepEqual({ alone, board, graph, boardAgain, closed: await laidOut(), events: await coachEvents(page), failures: page.failures }, {
    alone: { room: 1280, band: 'desktop', folded: false, columns: 3, rails: 0, minimap: null, coach: null },
    board: {
      1280: { room: 864, band: 'tablet', folded: true, columns: 2, rails: 1, minimap: null, coach: 'docked' },
      1160: { room: 744, band: 'tablet', folded: true, columns: 2, rails: 1, minimap: null, coach: 'docked' },
      1159: { room: 1159, band: 'desktop', folded: true, columns: 3, rails: 0, minimap: null, coach: 'sheet' },
      1696: { room: 1280, band: 'desktop', folded: false, columns: 3, rails: 0, minimap: null, coach: 'docked' },
      1440: { room: 1024, band: 'desktop', folded: true, columns: 3, rails: 0, minimap: null, coach: 'docked' },
    },
    graph: {
      1440: { room: 1024, band: 'desktop', folded: true, minimap: true, coach: 'docked' },
      1280: { room: 864, band: 'tablet', folded: true, minimap: null, coach: 'docked' },
    },
    boardAgain: { room: 864, band: 'tablet', folded: true, columns: 2, rails: 1, minimap: null, coach: 'docked' },
    closed: { room: 1280, band: 'desktop', folded: false, columns: 3, rails: 0, minimap: null, coach: null },
    events: ['roadmap_coach_opened {"entry":"head","frame":"docked"}'], failures: [],
  });
});

test('a room that lays out as a tablet beside Coach docked in a 1280 window keeps the desktop editor: Delete deletes, ⌘Z undoes and ⌘A selects every step on the Graph, and the tablet\'s touch editing stands down; a 1000 window without Coach has the tablet\'s', async (t) => {
  const page = await room.ownersRoom(t, { ...DESK, viewport: { width: 1280, height: 900 } });
  const editor = () => page.evaluate(() => ({
    room: document.querySelector('.st-root').getBoundingClientRect().width,
    coach: document.querySelector('.st-coach--docked') ? 'docked' : null,
    selection: document.querySelector('.st-selection-count')?.textContent ?? null,
    steps: window.scene.nodesById.size,
    touch: typeof window.editTap === 'function',
  }));
  await page.locator('[data-room-action="coach"]').click();
  await page.getByRole('complementary', { name: 'Coach', exact: true }).waitFor();
  await page.getByRole('radio', { name: 'Graph', exact: true }).click();
  await page.locator('.st-canvas').focus();
  // Delete acts on what the room has selected, so it is pressed once the room has taken the pick and told the scene; a
  // press in the same moment as the pick finds nothing selected.
  await page.evaluate(() => {
    window.scene.setSelection = (id) => { window.sceneSelection = id; };
    window.scene.select('solo');
  });
  await page.waitForFunction(() => window.sceneSelection === 'solo');
  await page.keyboard.press('Delete');
  await page.waitForFunction(() => !window.scene.nodesById.has('solo'));
  const deleted = await editor();
  await page.keyboard.press('ControlOrMeta+z');
  await page.waitForFunction(() => window.scene.nodesById.has('solo'));
  const undone = await editor();
  await page.keyboard.press('ControlOrMeta+a');
  await page.locator('.st-selection-count').waitFor();
  const everyStep = await editor();

  await page.locator('.st-coach-input').focus();
  await page.keyboard.press('Escape');
  await page.getByRole('complementary', { name: 'Coach', exact: true }).waitFor({ state: 'detached' });
  await page.setViewportSize({ width: 1000, height: 900 });
  await page.waitForFunction(() => document.querySelector('.st-root').getBoundingClientRect().width === 1000);
  await page.locator('.st-canvas').focus();
  await page.keyboard.press('ControlOrMeta+a');
  const tablet = await editor();
  assert.deepEqual({ deleted, undone, everyStep, tablet, failures: page.failures }, {
    deleted: { room: 864, coach: 'docked', selection: null, steps: 7, touch: false },
    undone: { room: 864, coach: 'docked', selection: null, steps: 8, touch: false },
    everyStep: { room: 864, coach: 'docked', selection: '8 selected', steps: 8, touch: false },
    tablet: { room: 1000, coach: null, selection: null, steps: 8, touch: true },
    failures: [],
  });
});

test('an owner asks what to do next and reads the answer as it streams, with Stop while it runs, the line of what Coach read under it, and its step link opening the step in place beside the conversation', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('[data-room-action="coach"]').click();
  const panel = page.getByRole('complementary', { name: 'Coach', exact: true });
  await play(page, { chunks: ['Start with [Read the wind](?step=wind). ', 'It unlocks **Leave the dock**.'], pause: true });
  await ask(page, 'what should I do next');
  await answered(page, 'Start with Read the wind.');
  const streaming = { log: await log(page), field: await panel.locator('.st-coach-input').getAttribute('placeholder'), stop: await panel.getByRole('button', { name: 'Stop', exact: true }).count(),
    send: await panel.getByRole('button', { name: 'Ask Coach', exact: true }).count(), offered: await page.evaluate(() => window.aiAsked[0].tools) };
  await page.evaluate(() => window.aiResume());
  await answered(page, 'It unlocks Leave the dock.');
  await panel.locator('.st-coach-read').waitFor();
  const read = { log: await log(page), field: await panel.locator('.st-coach-input').getAttribute('placeholder'), stop: await panel.getByRole('button', { name: 'Stop', exact: true }).count() };

  await panel.getByRole('button', { name: 'Read the wind', exact: true }).click();
  await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
  const inPlace = { hash: await page.evaluate(() => location.hash), panel: await panel.count(), kept: (await log(page)).length };

  await panel.locator('.st-coach-read').click();
  const whatCoachRead = { title: await panel.locator('.st-coach-title').innerText(), rows: await panel.locator('.st-coach-row').allInnerTexts(), foot: await panel.locator('.st-coach-rows-foot').innerText() };
  await panel.getByRole('button', { name: 'Back', exact: true }).click();

  await play(page, { calls: [{ name: 'get_progress', input: { treeId: TREE } }], pause: true });
  await ask(page, 'and after that');
  await panel.getByRole('button', { name: 'Stop', exact: true }).click();
  const stopping = await panel.locator('.st-coach-input').getAttribute('placeholder');
  await page.evaluate(() => window.aiResume());
  await settled(page);

  assert.deepEqual({ streaming, read, inPlace, whatCoachRead, stopping, stopped: (await log(page)).at(-1), events: await coachEvents(page), failures: page.failures }, {
    streaming: { log: ['what should I do next', 'Start with Read the wind.'], field: 'Reading your roadmap…', stop: 1, send: 0,
      offered: ['get_tree', 'get_nodes', 'find_nodes', 'get_progress', 'get_diagnostics', 'set_progress', 'update_node', 'create_node', 'connect', 'propose_roadmap_change'] },
    read: { log: ['what should I do next', 'Start with Read the wind. It unlocks Leave the dock. | Read Learn to sail · 8 steps · your progress'], field: 'Ask about your roadmap', stop: 0 },
    inPlace: { hash: `#/app/${TREE}?step=wind`, panel: 1, kept: 2 },
    whatCoachRead: { title: 'What Coach read', rows: ['Learn to sail\n8 steps · 3 done'], foot: 'A step read twice counts once.' },
    stopping: 'Stopping…', stopped: 'Stopped. | Read Learn to sail · 8 steps · your progress',
    events: ['roadmap_coach_opened {"entry":"head","frame":"docked"}', 'roadmap_coach_read_opened', 'roadmap_coach_stopped'], failures: [],
  });
});

test('a reader who scrolls back while an answer streams is left where they read, and follows it again from its end', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('[data-room-action="coach"]').click();
  const scroller = page.locator('.st-coach-scroll');
  const place = () => scroller.evaluate((list) => ({ top: list.scrollTop, gap: Math.round(list.scrollHeight - list.clientHeight - list.scrollTop) }));
  const scrollTo = (top) => scroller.evaluate((list, to) => new Promise((done) => {
    list.scrollTop = to;
    requestAnimationFrame(() => requestAnimationFrame(done));
  }), top);
  const long = 'Read the wind before you leave the dock.\n\n'.repeat(40);

  await play(page, { chunks: [`${long}First part.`, `\n\n${long}Second part.`], pause: true });
  await ask(page, 'what should I do next');
  await answered(page, 'First part.');
  const followed = await place();

  await scrollTo(100);
  await page.evaluate(() => window.aiResume());
  await answered(page, 'Second part.');
  await settled(page);
  const readingBack = await place();

  await scrollTo(1_000_000);
  await play(page, { text: `${long}Third part.` });
  await ask(page, 'and after that');
  await answered(page, 'Third part.');
  await settled(page);

  assert.deepEqual({ followed: followed.gap, readingBack: readingBack.top, returned: (await place()).gap, failures: page.failures },
    { followed: 0, readingBack: 100, returned: 0, failures: [] });
});

test('an answer in Markdown is a bubble a block, as board 07.1 draws it: its heading a heading, its list a list, its quote and code framed apart with the code on the sunken surface, its rule a bare hairline across the column, and its step link a button in the brand ink', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('[data-room-action="coach"]').click();
  await play(page, { text: '## Read the wind first\n\nYou can start **now**.\n\n1. Watch the water\n2. Check the flag\n\n> Gusts arrive first.\n\n```\nF3\n```\n\n---\n\nThen [Leave the dock](?step=dock).' });
  await ask(page, 'where do I start');
  await settled(page);
  const answer = page.locator('.st-coach-message--coach').last();
  await answer.locator('button.md-step-link', { hasText: 'Leave the dock' }).waitFor();
  await answer.locator('.st-coach-rule hr').waitFor();
  await answer.locator('pre').waitFor();
  assert.deepEqual(await answer.evaluate((message) => {
    const probe = message.appendChild(document.createElement('span'));
    const ink = (value) => {
      probe.style.color = value;
      return getComputedStyle(probe).color;
    };
    const tone = (value) => {
      probe.style.backgroundColor = value;
      return getComputedStyle(probe).backgroundColor;
    };
    const tokens = { brand: ink('var(--color-brand)'), sunken: tone('var(--surface-sunken)') };
    probe.remove();
    const link = getComputedStyle(message.querySelector('button.md-step-link'));
    const rule = message.querySelector('.st-coach-rule');
    return {
      blocks: [...message.children].filter((child) => child.classList.contains('md')).map((child) => [child.className, [...child.children].map((each) => each.tagName.toLowerCase())]),
      stepLink: [message.querySelector('button.md-step-link').textContent, link.color === tokens.brand, link.textDecorationLine, link.fontWeight],
      code: getComputedStyle(message.querySelector('pre')).backgroundColor === tokens.sunken,
      rule: [getComputedStyle(rule).backgroundColor, Math.abs(rule.querySelector('hr').getBoundingClientRect().width - (message.getBoundingClientRect().width - 32)) < 1],
    };
  }), {
    blocks: [['h3'], ['p'], ['ol'], ['blockquote'], ['pre']].map((tags) => ['st-coach-bubble st-coach-bubble--coach md', tags])
      .concat([['st-coach-rule md', ['hr']], ['st-coach-bubble st-coach-bubble--coach md', ['p']]]),
    stepLink: ['Leave the dock', true, 'none', '500'],
    code: true,
    rule: ['rgba(0, 0, 0, 0)', true],
  });
  assert.deepEqual(page.failures, []);
});

test('"mark Tie a bowline done" marks it: the conversation shows the receipt, the room\'s band offers Undo over the Board, Undo takes it back and the receipt reads Undone, and nothing is left to press twice', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('[data-room-action="coach"]').click();
  const panel = page.getByRole('complementary', { name: 'Coach', exact: true });
  await play(page, { calls: [{ name: 'set_progress', input: { treeId: TREE, nodeId: 'bowline', status: 'complete' } }] }, { text: 'Marked.' });
  await ask(page, 'mark Tie a bowline done');
  await answered(page, 'Marked.');
  await settled(page);
  const band = page.locator('.st-board-toast');
  await band.waitFor();
  const marked = { log: await log(page), band: await band.innerText(), columns: await boardColumns(page) };
  await band.getByRole('button', { name: 'Undo', exact: true }).click();
  await panel.locator('.st-coach-receipt', { hasText: 'Undone' }).waitFor();
  await page.locator('.st-board-toast', { hasText: 'Undone' }).waitFor();
  assert.deepEqual({ marked, undone: { log: await log(page), band: await page.locator('.st-board-toast').innerText(), undo: await page.getByRole('button', { name: 'Undo', exact: true }).count(),
    offered: await page.evaluate(() => window.pageCoach().getSnapshot().writes.length), columns: await boardColumns(page) },
  events: await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_coach_write_undone').map(({ props }) => props)), issues: await page.evaluate(() => window.issues), failures: page.failures }, {
    marked: { log: ['mark Tie a bowline done', 'Marked. | Marked done · Tie a bowline | Read Learn to sail · 8 steps · your progress'], band: 'Marked done · Tie a bowline\nUndo',
      columns: ['locked: Leave the dock, Sail a triangle, Sail solo', 'upNext: Read the wind', 'done: Tie a bowline, Choose a sailing course, Name the boat parts, Rig the boat'] },
    undone: { log: ['mark Tie a bowline done', 'Marked. | Undone | Read Learn to sail · 8 steps · your progress'], band: 'Undone', undo: 0, offered: 0,
      columns: ['locked: Leave the dock, Sail a triangle, Sail solo', 'upNext: Read the wind, Tie a bowline', 'done: Choose a sailing course, Name the boat parts, Rig the boat'] },
    events: [{ ability: 'set_progress', outcome: 'undone' }], issues: [], failures: [],
  });
});

test('a reader\'s head carries Coach\'s ✦ before Share and Fork, named and keyed as the owner\'s; its Coach reads "Read-only", asks about this roadmap, is offered the reads alone, a change it is asked for leaves no receipt and no band, and Esc gives focus back to the ✦', async (t) => {
  const owners = await room.ownersRoom(t);
  await owners.close();
  const context = await room.browser.newContext(DESK);
  t.after(() => context.close());
  const doors = (page) => page.locator('.wm-head').evaluate((head) => [...head.querySelectorAll('[data-room-action]')].map((control) => control.dataset.roomAction));
  const page = await room.open(context, { account: 'u_reader', address: `#/t/${TREE}` });
  await page.locator('.st-roadmap-progress').waitFor();
  const summon = page.locator('.wm-head [data-room-action="coach"]');
  await summon.waitFor();
  await page.evaluate(() => document.fonts.ready);
  await summon.hover();
  const tooltip = summon.locator('..').locator(':scope > span');
  await tooltip.waitFor();
  const head = { doors: await doors(page), tooltip: await tooltip.textContent(),
    name: await summon.getAttribute('aria-label'), keys: await summon.getAttribute('aria-keyshortcuts'), expanded: await summon.getAttribute('aria-expanded') };
  await summon.click();
  const panel = page.getByRole('complementary', { name: 'Coach', exact: true });
  await panel.waitFor();
  const fresh = { expanded: await summon.getAttribute('aria-expanded'), scope: await panel.locator('.st-coach-scope').innerText(), placeholder: await panel.locator('.st-coach-input').getAttribute('placeholder'), greeting: await log(page) };
  await play(page, { calls: [{ name: 'set_progress', input: { treeId: TREE, nodeId: 'bowline', status: 'complete' } }] }, { text: 'I can’t change Learn to sail: it isn’t yours.' });
  await ask(page, 'Mark Tie a bowline done');
  await answered(page, 'I can’t change Learn to sail');
  await settled(page);
  const asked = { log: await log(page), offered: await page.evaluate(() => window.aiAsked[0].tools), receipts: await panel.locator('.st-coach-receipt').count(),
    bands: await page.locator('.st-board-toast').count(), marks: room.serverRows('overlay').filter((row) => row.id === 'bowline').length };
  await page.keyboard.press('Escape');
  await panel.waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.activeElement.matches('.wm-head [data-room-action="coach"]'));
  const closed = await summon.getAttribute('aria-expanded');
  assert.deepEqual({ head, fresh, asked, closed, opened: await told(page, 'roadmap_coach_opened'), failures: page.failures }, {
    head: { doors: ['coach', 'share', 'fork'], tooltip: 'Coach⌘K', name: 'Coach', keys: 'Meta+K', expanded: 'false' },
    fresh: { expanded: 'true', scope: 'Learn to sail · Read-only', placeholder: 'Ask about this roadmap', greeting: ['Hi, I’m Coach. I know Learn to sail — every step.'] },
    asked: { log: ['Mark Tie a bowline done', 'I can’t change Learn to sail: it isn’t yours. | Read Learn to sail · 8 steps'],
      offered: ['get_tree', 'get_nodes', 'find_nodes', 'get_progress', 'get_diagnostics'], receipts: 0, bands: 0, marks: 0 },
    closed: 'false',
    opened: ['roadmap_coach_opened {"entry":"head","frame":"docked"}'], failures: [],
  });
});

test('a signed-out browser asks on its installation credential, minting nothing as the room opens; its direct write lands on the browser\'s copy and its band leaves by itself after six seconds, the Undo let go', async (t) => {
  room.reset();
  const context = await room.browser.newContext(DESK);
  t.after(() => context.close());
  await context.addInitScript(() => localStorage.setItem('windmill:ai-installation', 'A'.repeat(43)));
  const page = await room.open(context, { seed: true });
  await page.locator('[data-room-action="coach"]').click();
  const panel = page.getByRole('complementary', { name: 'Coach', exact: true });
  await panel.waitFor();
  const seat = await page.evaluate(async () => ({ seat: window.aiClient.transport.seat(), credential: await window.aiClient.transport.installation({ issue: false }) }));
  await play(page, { calls: [{ name: 'set_progress', input: { treeId: TREE, nodeId: 'bowline', status: 'complete' } }] }, { text: 'Marked.' });
  await ask(page, 'mark Tie a bowline done');
  const band = page.locator('.st-board-toast');
  await band.waitFor();
  const shown = Date.now();
  await band.waitFor({ state: 'detached', timeout: 30000 });
  const stood = Date.now() - shown;
  assert.ok(stood >= 5500, `the band stood ${stood} ms`);
  assert.deepEqual({ seat, doors: room.host.aiDoors, log: await log(page), offered: await page.evaluate(() => window.pageCoach().getSnapshot().writes.length),
    columns: (await boardColumns(page)).at(-1), failures: page.failures }, {
    seat: { seat: 'anon', credential: 'A'.repeat(43) }, doors: [],
    log: ['mark Tie a bowline done', 'Marked. | Marked done · Tie a bowline | Read Learn to sail · 8 steps · your progress'], offered: 0,
    columns: 'done: Tie a bowline, Choose a sailing course, Name the boat parts, Rig the boat', failures: [],
  });
});

test('a signed-out browser\'s band Undo takes back the step Coach added and its receipt reads Undone as the browser draws it, since its copy sends nothing until a sign-in adds its work', async (t) => {
  room.reset();
  const context = await room.browser.newContext(DESK);
  t.after(() => context.close());
  await context.addInitScript(() => localStorage.setItem('windmill:ai-installation', 'A'.repeat(43)));
  const page = await room.open(context, { seed: true });
  await page.locator('[data-room-action="coach"]').click();
  const panel = page.getByRole('complementary', { name: 'Coach', exact: true });
  await panel.waitFor();
  await play(page, { calls: [{ name: 'create_node', input: { treeId: TREE, label: 'Read a tide table', prerequisites: ['wind'] } }] }, { text: 'Added.' });
  await ask(page, 'add reading a tide table after the wind');
  await answered(page, 'Added.');
  await settled(page);
  const band = page.locator('.st-board-toast');
  await band.waitFor();
  const added = { log: await log(page), band: await band.innerText(), tide: await page.locator('.st-board-card-title', { hasText: 'Read a tide table' }).count() };
  await band.getByRole('button', { name: 'Undo', exact: true }).click();
  await panel.locator('.st-coach-receipt', { hasText: 'Undone' }).waitFor();
  await page.locator('.st-board-toast', { hasText: 'Undone' }).waitFor();
  assert.deepEqual({ added, undone: { log: await log(page), band: await page.locator('.st-board-toast').innerText(), tide: await page.locator('.st-board-card-title', { hasText: 'Read a tide table' }).count(),
    offered: await page.evaluate(() => window.pageCoach().getSnapshot().writes.length) },
  events: await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_coach_write_undone').map(({ props }) => props)), issues: await page.evaluate(() => window.issues), failures: page.failures }, {
    added: { log: ['add reading a tide table after the wind', 'Added. | Step added · Read a tide… · needs Read the… | Read Learn to sail · 8 steps · your progress'],
      band: 'Step added · Read a tide… · needs Read the…\nUndo', tide: 1 },
    undone: { log: ['add reading a tide table after the wind', 'Added. | Undone | Read Learn to sail · 8 steps · your progress'], band: 'Undone', tide: 0, offered: 0 },
    events: [{ ability: 'create_node', outcome: 'undone' }], issues: [], failures: [],
  });
});

test('a fresh chat greets and offers three questions; a question asked with no connection stays in the field under the offline notice; and each access state and each fault says its sentence, the field open under it for the question that asks again', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('[data-room-action="coach"]').click();
  const panel = page.getByRole('complementary', { name: 'Coach', exact: true });
  await panel.waitFor();
  const fresh = { greeting: await log(page), questions: await panel.locator('.st-coach-suggestion').allInnerTexts() };
  await page.evaluate(() => window.connect(false));
  await ask(page, 'Should I add a night sail?');
  await panel.locator('.st-coach-notice').waitFor();
  const offline = { scope: await panel.locator('.st-coach-scope').innerText(), notice: await panel.locator('.st-coach-notice').innerText(), field: await panel.locator('.st-coach-input').inputValue(),
    messages: await panel.locator('.st-coach-message--person').count() };
  await page.evaluate(() => window.connect(true));

  const renews = Date.UTC(2026, 11, 1, 9, 0);
  const says = async (patch) => {
    await page.evaluate((state) => window.pageCoach().publish({ refusal: null, fault: null, ...state }), patch);
    return (await panel.locator('.st-coach-notice').innerText()).replace(/\n+/g, ' | ');
  };
  const sentences = {
    busy: await says({ refusal: { state: 'busy' } }),
    tooLong: await says({ refusal: { state: 'too-long' } }),
    allowance: await says({ refusal: { state: 'allowance', resetsAt: renews } }),
    day: await says({ refusal: { state: 'capacity', period: 'day', resetsAt: renews } }),
    month: await says({ refusal: { state: 'capacity', period: 'month' } }),
    monthBack: await says({ refusal: { state: 'capacity', period: 'month', resetsAt: renews } }),
    signIn: await says({ refusal: { state: 'sign-in' } }),
    update: await says({ refusal: { state: 'update' } }),
    off: await says({ refusal: { state: 'off' } }),
    didNotAnswer: await says({ refusal: { state: 'did-not-answer' } }),
    noRoom: await says({ fault: 'no-room' }),
    gone: await says({ fault: 'gone' }),
    unsaved: await says({ fault: 'unsaved' }),
    noAnswer: await says({ fault: 'no-answer' }),
  };
  await says({ refusal: { state: 'sign-in' } });
  const fieldUnderARefusal = await panel.locator('.st-coach-input').isEnabled();
  await panel.getByRole('button', { name: 'Sign in', exact: true }).click();

  assert.deepEqual({ fresh, offline, sentences, fieldUnderARefusal, signIns: await page.evaluate(() => window.signIns), failures: page.failures }, {
    fresh: { greeting: ['Hi, I’m Coach. I know Learn to sail — every step, and where you are on it.'], questions: ['What should I do next?', 'Is my plan realistic?', 'What am I missing?'] },
    offline: { scope: 'Learn to sail · Offline', notice: 'No connection. Your question is kept here.\n\nTry again', field: 'Should I add a night sail?', messages: 0 },
    sentences: {
      busy: 'Coach is answering another message. Try again when it finishes.',
      tooLong: 'That question is too long to send. Shorten it and ask again.',
      allowance: 'You have used all of your AI allowance. | You can use Coach again on December 1 at 9:00 AM.',
      day: 'Coach’s shared free AI capacity is unavailable for today. Signing in does not bypass this limit. | You can use Coach again on December 1 at 9:00 AM. | Use your own AI agent',
      month: 'Coach is paused for everyone this month. | Use your own AI agent',
      monthBack: 'Coach is paused for everyone this month. It comes back on December 1. | Use your own AI agent',
      signIn: 'Sign in to continue. | Sign in',
      update: 'This version can’t ask Coach any more. Update Windmill to continue. | Update',
      off: 'This Windmill does not have Coach. You can still read your roadmap.',
      didNotAnswer: 'Coach didn’t answer. Try again in a moment. | Try again',
      noRoom: 'This conversation is about another roadmap. Open that roadmap to ask more.',
      gone: 'That conversation isn’t here any more.',
      unsaved: 'Your message couldn’t be saved. Try again.',
      noAnswer: 'Coach didn’t answer. Try again in a moment.',
    },
    fieldUnderARefusal: true, signIns: 1, failures: [],
  });
});

test('History lists every conversation tagged with its roadmap, About its step or All roadmaps, the current roadmap\'s first; it filters by roadmap from its title, opens one, and deletes one with Undo in the band', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('[data-room-action="coach"]').click();
  const panel = page.getByRole('complementary', { name: 'Coach', exact: true });
  await play(page, { text: 'Read the wind.' }, { text: 'Watch the telltales first.' }, { calls: [{ name: 'list_trees', input: {} }] }, { text: 'This one.' });
  await ask(page, 'What’s next?');
  await answered(page, 'Read the wind.');
  await settled(page);
  await page.locator('.st-board-card-title', { hasText: 'Read the wind' }).click();
  await page.locator('.st-step-ask-coach').click();
  await panel.getByRole('button', { name: 'How do I start?' }).click();
  await answered(page, 'Watch the telltales first.');
  await settled(page);
  await page.evaluate(async () => {
    const coach = window.pageCoach();
    await coach.send({ question: 'Which roadmap first?', about: { treeId: null } });
    while (coach.running) await coach.running.done;
  });

  const rows = () => panel.locator('.st-coach-row-open').evaluateAll((opened) => opened.map((row) => row.innerText.replace(/\n+/g, ' | ')));
  await panel.getByRole('button', { name: 'History', exact: true }).click();
  await panel.locator('.st-coach-row').first().waitFor();
  const listed = { title: await panel.locator('.st-coach-title').innerText(), rows: await rows(), heading: await panel.locator('.st-coach-rows-heading').innerText(),
    filter: await panel.getByRole('combobox', { name: 'Roadmap', exact: true }).locator('option').allInnerTexts() };
  await panel.getByRole('combobox', { name: 'Roadmap', exact: true }).selectOption(TREE);
  const filtered = await rows();
  await panel.getByRole('combobox', { name: 'Roadmap', exact: true }).selectOption('');

  await panel.locator('.st-coach-row', { hasText: 'What’s next?' }).getByRole('button', { name: 'Delete conversation', exact: true }).click();
  const band = page.locator('.st-board-toast', { hasText: 'Conversation deleted' });
  await band.waitFor();
  const deleted = await rows();
  await band.getByRole('button', { name: 'Undo', exact: true }).click();
  await panel.locator('.st-coach-row', { hasText: 'What’s next?' }).waitFor();
  const restored = await rows();

  await panel.locator('.st-coach-row-open', { hasText: 'Which roadmap first?' }).click();
  await answered(page, 'This one.');
  assert.deepEqual({ listed, filtered, deleted, restored, opened: { scope: await panel.locator('.st-coach-scope').innerText(), log: await log(page) }, failures: page.failures }, {
    listed: { title: 'History', rows: ['How do I start? | About Read the wind | Today', 'What’s next? | Learn to sail | Today', 'Which roadmap first? | All roadmaps | Today'],
      heading: 'Other conversations', filter: ['Every roadmap', 'Learn to sail'] },
    filtered: ['How do I start? | About Read the wind | Today', 'What’s next? | Learn to sail | Today'],
    deleted: ['How do I start? | About Read the wind | Today', 'Which roadmap first? | All roadmaps | Today'],
    restored: ['How do I start? | About Read the wind | Today', 'What’s next? | Learn to sail | Today', 'Which roadmap first? | All roadmaps | Today'],
    opened: { scope: 'All roadmaps', log: ['Which roadmap first?', 'This one. | Read your roadmaps · 1'] },
    failures: [],
  });
});

test('one picture is attached to a question, removed, refused where it is no picture, and sent with the question; each is told with no word of it', async (t) => {
  const page = await room.ownersRoom(t);
  await page.locator('[data-room-action="coach"]').click();
  const panel = page.getByRole('complementary', { name: 'Coach', exact: true });
  await panel.waitFor();
  const picker = panel.locator('.st-coach-file');
  await picker.setInputFiles({ name: 'chart.png', mimeType: 'image/png', buffer: PIXEL });
  await panel.getByRole('img', { name: 'Photo ready to send', exact: true }).waitFor();
  const attached = await panel.getByRole('button', { name: 'Add photo', exact: true }).isDisabled();
  await panel.getByRole('button', { name: 'Remove photo', exact: true }).click();
  await picker.setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('not a picture') });
  await panel.locator('.st-coach-notice').waitFor();
  const refused = await panel.locator('.st-coach-notice').innerText();
  await picker.setInputFiles({ name: 'chart.png', mimeType: 'image/png', buffer: PIXEL });
  await panel.getByRole('img', { name: 'Photo ready to send', exact: true }).waitFor();
  await play(page, { text: 'Three steps.' });
  await ask(page, 'Turn this into steps');
  await answered(page, 'Three steps.');
  await settled(page);
  assert.deepEqual({ attached, refused, sent: await page.evaluate(() => window.aiAsked[0].pictures), shown: await panel.getByRole('img', { name: 'Photo', exact: true }).count(),
    line: (await log(page)).at(-1), drafts: await panel.getByRole('img', { name: 'Photo ready to send', exact: true }).count(), events: (await coachEvents(page)).slice(1), failures: page.failures }, {
    attached: true, refused: 'Choose a supported photo. Use JPEG or PNG.', sent: 1, shown: 1, line: 'Three steps. | Read the photo · Learn to sail · 8 steps', drafts: 0,
    events: ['roadmap_coach_picture_added {"source":"file"}', 'roadmap_coach_picture_removed', 'roadmap_coach_picture_failed {"source":"file","reason":"unsupported"}',
      'roadmap_coach_picture_added {"source":"file"}'],
    failures: [],
  });
});
