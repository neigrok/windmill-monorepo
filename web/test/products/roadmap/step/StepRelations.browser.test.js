import test, { after } from 'node:test';
import assert from 'node:assert/strict';

import { createStepDetailHost, calls, card, events, hash } from './stepDetailHost.js';

const host = createStepDetailHost('relations');
const { start, openRoom } = host;
after(host.close);

const HOUR = 3600e3;
const line = (page) => page.locator('.st-step-relation-item').evaluateAll((items) => items.map((item) => `${item.textContent}${item.getAttribute('aria-expanded') === 'true' ? ' ▴' : ''}`));
const regions = (page) => page.locator('.st-step-relation').evaluateAll((shown) => shown.map((region) => region.innerText.split('\n').filter(Boolean)));
// The page's outline: each heading's level and words, in order.
const outline = (page) => page.locator('.st-board-step-layer').evaluate((layer) => [...layer.querySelectorAll('h2, h3, h4, h5')].map((heading) => `${heading.tagName} ${heading.textContent}`));

test('Chromium: each item of the relation line opens in place beneath it, in the line’s order and several at once, under the relations\' own heading; an empty one is absent and a reader has no Branch', async () => {
  await start();
  const errors = [];
  const page = await openRoom({ viewport: { width: 1440, height: 960 }, start: '#/app/sail?step=wind' }, errors);
  const reader = await openRoom({ viewport: { width: 1440, height: 960 }, editable: false, start: '#/app/sail?step=bowline' }, errors);
  try {
    assert.deepEqual([await line(page), await regions(page)], [['Requires1', 'Opens1', 'Branch'], []]);
    await page.getByRole('button', { name: /^Branch/ }).click();
    await page.getByRole('button', { name: /^Requires/ }).click();
    await page.getByRole('button', { name: /^Opens/ }).click();
    assert.deepEqual([await line(page), await regions(page)], [['Requires1 ▴', 'Opens1 ▴', 'Branch ▴'], [
      ['Requires', 'Name the boat parts', 'Done'],
      ['Opens', 'Leave the dock', 'Locked · 1 to go', 'Completing this step makes 1 step Up next.'],
      ['Branch', '2 steps lead here and 3 follow from it.', 'Show on Board'],
    ]]);
    const opens = page.getByRole('button', { name: /^Opens/ });
    assert.equal(await opens.getAttribute('aria-controls'), await page.getByRole('region', { name: 'Opens' }).getAttribute('id'));
    await opens.click();
    assert.deepEqual(await line(page), ['Requires1 ▴', 'Opens1', 'Branch ▴']);
    assert.deepEqual(await outline(page), ['H2 Read the wind', 'H3 Only you', 'H3 Related', 'H4 Requires', 'H4 Branch']);
    assert.deepEqual((await events(page)).slice(1), ['branch', 'requires', 'opens'].map((relation) => `roadmap_board_step_action {"surface":"document","action":"relation","relation":"${relation}","door":"line"}`));

    await reader.getByRole('article', { name: 'Tie a bowline' }).waitFor();
    await reader.getByRole('button', { name: /^Opens/ }).click();
    assert.deepEqual([await line(reader), await regions(reader)], [['Requires1', 'Opens1 ▴'], [['Opens', 'Sail solo', 'Locked · 4 to go']]]);
    assert.deepEqual(await outline(reader), ['H2 Tie a bowline', 'H3 Related', 'H4 Opens']);
    assert.deepEqual(errors, []);
  } finally {
    await page.context().close();
    await reader.context().close();
  }
});

test('Chromium: a relation row is a link to its step that opens it in place as a new history entry, and Back returns', async () => {
  await start();
  const errors = [];
  const page = await openRoom({ viewport: { width: 1440, height: 960 }, start: '#/app/sail?step=wind' }, errors);
  try {
    await page.getByRole('button', { name: /^Opens/ }).click();
    const row = page.getByRole('link', { name: 'Leave the dock, locked' });
    assert.equal(await row.getAttribute('href'), '/step-detail-test#/app/sail?step=dock');
    await row.click();
    await page.getByRole('article', { name: 'Leave the dock' }).waitFor();
    assert.equal(await hash(page), '#/app/sail?step=dock');
    await page.goBack();
    await page.getByRole('article', { name: 'Read the wind' }).waitFor();
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

test('Chromium: Show on Board closes the step and scopes the Board to its branch; a locked step has no Branch', async () => {
  await start();
  const errors = [];
  const page = await openRoom({ viewport: { width: 1440, height: 960 } }, errors);
  const column = (name) => page.evaluate((name) => [...document.querySelectorAll(`[data-column="${name}"] .st-board-card-title`)].map((title) => title.textContent), name);
  try {
    await card(page, 'Leave the dock').click();
    assert.deepEqual(await line(page), ['Requires2', 'Opens1']);
    await page.keyboard.press('Escape');
    await page.getByRole('article').waitFor({ state: 'detached' });
    await card(page, 'Read the wind').click();
    await page.getByRole('button', { name: /^Branch/ }).click();
    await page.getByRole('button', { name: 'Show on Board', exact: true }).click();
    await page.getByRole('article').waitFor({ state: 'detached' });
    assert.deepEqual([await calls(page), await column('locked'), await column('upNext'), await hash(page), (await events(page)).at(-1)], [
      ['branch wind'], ['Leave the dock', 'Sail a triangle', 'Sail solo'], ['Read the wind'], '#/app/sail',
      'roadmap_board_step_action {"surface":"document","action":"viewBranch"}',
    ]);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

test('Chromium: History says the step’s deeds newest first by day, alike ones in a row once with how many times, and past ten rows Show all', async () => {
  await start();
  const errors = [];
  // Noon, so two hours ago is today whenever the test runs.
  const now = new Date(2026, 10, 18, 12).getTime();
  const history = [
    { id: 'e1', nodeId: 'wind', actor: 'You', verb: 'edited', summary: 'edited the description', label: 'Read the wind', at: now - 3 * HOUR },
    { id: 'e2', nodeId: 'wind', actor: 'You', verb: 'edited', summary: 'edited the description', label: 'Read the wind', at: now - 2 * HOUR },
    { id: 'e3', nodeId: 'dock', actor: 'You', verb: 'edited', summary: 'edited the description', label: 'Leave the dock', at: now - HOUR },
    ...Array.from({ length: 11 }, (_, index) => ({ id: `r${index}`, nodeId: 'wind', actor: 'You', verb: 'renamed', label: `Name ${index}`, at: now - (30 + index) * 24 * HOUR })),
  ];
  const page = await openRoom({ viewport: { width: 1440, height: 960 }, history, start: '#/app/sail?step=wind', clock: now }, errors);
  const rows = () => page.locator('.st-step-history-row').evaluateAll((shown) => shown.map((row) => row.innerText.replace(/\s+/g, ' ').trim()));
  try {
    assert.deepEqual(await line(page), ['Requires1', 'Opens1', 'Branch', 'History13']);
    await page.getByRole('button', { name: /^History/ }).click();
    const shown = await rows();
    assert.deepEqual([shown.length, shown[0], await page.locator('.st-step-history-day h5').first().textContent()], [10, 'Y You edited the description · 2 times 2h', 'Today']);
    assert.deepEqual(await page.locator('.st-step-history-row time').first().evaluate((time) => getComputedStyle(time).fontVariantNumeric), 'tabular-nums');
    await page.getByRole('button', { name: 'Show all', exact: true }).click();
    assert.deepEqual([(await rows()).length, await page.getByRole('button', { name: 'Show all', exact: true }).count()], [12, 0]);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

test('Chromium: an owner edits the requirements inside Requires with today’s picker, and a step that needs nothing still offers it', async () => {
  await start();
  const errors = [];
  const page = await openRoom({ viewport: { width: 1440, height: 960 }, editingEnabled: true, start: '#/app/sail?step=bowline' }, errors);
  try {
    await page.getByRole('button', { name: /^Requires/ }).click();
    await page.getByRole('button', { name: 'Edit requirements', exact: true }).click();
    const picker = page.locator('.st-step-relation--requires .st-inline-field--prerequisites');
    await picker.waitFor();
    await picker.getByRole('checkbox', { name: /Read the wind/ }).click();
    await picker.getByRole('button', { name: 'Save', exact: true }).click();
    await picker.waitFor({ state: 'detached' });
    assert.deepEqual([await page.evaluate(() => window.editRequests), await page.locator('.st-step-relation--requires .st-step-relation-row').allInnerTexts()],
      [[{ id: 'bowline', prerequisites: ['parts', 'wind'] }], ['Name the boat parts\nDone', 'Read the wind\nUp next']]);
    await page.waitForFunction(() => document.activeElement.textContent === 'Edit requirements');

    await page.getByRole('button', { name: 'Edit requirements', exact: true }).click();
    await picker.waitFor();
    await page.keyboard.press('Escape');
    await picker.waitFor({ state: 'detached' });
    assert.equal(await page.getByRole('article', { name: 'Tie a bowline' }).count(), 1);

    await page.evaluate(() => { location.hash = '#/app/sail?step=course'; });
    await page.getByRole('article', { name: 'Choose a sailing course' }).waitFor();
    assert.deepEqual((await line(page))[0], 'Requires');
    await page.getByRole('button', { name: /^Requires/ }).click();
    assert.deepEqual(await regions(page), [['Requires', 'Edit requirements']]);
    assert.deepEqual((await events(page)).filter((event) => event.startsWith('roadmap_step_edit')), [
      'roadmap_step_edit {"step":"open","field":"prerequisites"}',
      'roadmap_step_edit {"step":"change","field":"prerequisites"}',
      'roadmap_step_edit {"step":"saved","field":"prerequisites"}',
      'roadmap_step_edit {"step":"open","field":"prerequisites"}',
      'roadmap_step_edit {"step":"cancel","field":"prerequisites"}',
    ]);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});
