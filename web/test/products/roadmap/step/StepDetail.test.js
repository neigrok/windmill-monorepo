import test, { after } from 'node:test';
import assert from 'node:assert/strict';

import { createStepDetailHost, calls, card, events, focusedName, hash, learnToSailNodes } from './stepDetailHost.js';

const host = createStepDetailHost('detail');
const { start, openRoom } = host;
after(host.close);

// Where the page's parts stand: the column's left edge and width, the bar's corner, and what the bar and the page hold.
const layout = (page) => page.evaluate(() => {
  const box = (selector) => document.querySelector(selector)?.getBoundingClientRect() ?? null;
  const title = box('.st-step-title');
  const corner = box('.st-step-corner');
  return {
    column: [Math.round(title.left), Math.round(box('.st-step-relations').width)],
    corner: Math.round(innerWidth - corner.right),
    bar: [...document.querySelectorAll('.st-step-bar button')].map((button) => button.getAttribute('aria-label') ?? button.textContent),
    headings: [...document.querySelectorAll('.st-board-step-layer h2, .st-board-step-layer h3')].map((heading) => heading.textContent),
    relations: [...document.querySelectorAll('.st-step-relation-item')].map((item) => item.textContent),
  };
});

for (const width of [1000, 1440, 1920]) {
  test(`Chromium ${width}: the page is one column centred in the window under its step bar, Open in Graph once, ⋯ and × at the corner`, async () => {
    await start();
    const errors = [];
    const page = await openRoom({ viewport: { width, height: 900 } }, errors);
    try {
      await card(page, 'Read the wind').click();
      await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
      assert.deepEqual(await layout(page), {
        column: [(width - 576) / 2, 576],
        corner: 16,
        bar: ['Back to Learn to sail', 'Open in Graph', 'More', 'Close'],
        headings: ['Read the wind', 'Only you', 'Related'],
        relations: ['Requires1', 'Opens1', 'Branch'],
      });
      assert.deepEqual([
        await page.locator('.st-step-prose').textContent(),
        await page.locator('.st-step-text .st-step-link').allTextContents(),
        await page.locator('.st-step-meta').innerText(),
      ], ['Learn to spot shifts in wind direction.', ['Sailing basics'], 'Up next\n·\nSky']);
      await page.getByRole('button', { name: 'More', exact: true }).click();
      assert.deepEqual(await page.getByRole('menuitem').allTextContents(), ['Copy link', 'Delete step']);
      await page.keyboard.press('Escape');
      assert.equal(await focusedName(page), 'More');
      assert.equal(await page.locator('.st-step-bar').getAttribute('class'), 'st-step-bar');
      await page.setViewportSize({ width, height: 480 });
      await page.locator('.st-step-page-scroll').evaluate((scroll) => { scroll.scrollTop = 200; });
      await page.locator('.st-step-bar.is-scrolled').waitFor();
      assert.deepEqual(errors, []);
    } finally { await page.context().close(); }
  });
}

test('Chromium: Escape closes the page from its bar and its text alike, and focus returns to the card it came from', async () => {
  await start();
  const errors = [];
  const page = await openRoom({ viewport: { width: 1440, height: 900 } }, errors);
  try {
    await card(page, 'Read the wind').focus();
    await page.keyboard.press('Enter');
    const article = page.getByRole('article', { name: 'Read the wind', exact: true });
    await article.waitFor();
    assert.equal(await article.evaluate((element) => element === document.activeElement), true);
    await page.getByRole('button', { name: 'Open in Graph', exact: true }).focus();
    await page.keyboard.press('Escape');
    await article.waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement?.dataset.stepId === 'wind');
    assert.deepEqual([await focusedName(page), await hash(page)], ['Read the wind', '#/app/sail']);

    await card(page, 'Tie a bowline').click();
    await page.getByRole('button', { name: 'Close', exact: true }).click();
    await page.getByRole('article').waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement?.dataset.stepId === 'bowline');
    assert.deepEqual(await events(page), [
      'roadmap_board_step_open {"surface":"document","column":"upNext","door":"card"}',
      'roadmap_board_step_open {"surface":"document","column":"upNext","door":"card"}',
    ]);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

test('Chromium: crossing 744px keeps one page on one live layer: focus, Back and Escape still work', async () => {
  await start();
  const errors = [];
  const page = await openRoom({ viewport: { width: 1440, height: 960 } }, errors);
  const focusIs = () => page.evaluate(() => (document.activeElement.matches('article') ? 'article' : document.activeElement.getAttribute('aria-label')));
  try {
    await card(page, 'Read the wind').click();
    await page.getByRole('article', { name: 'Read the wind' }).waitFor();
    await page.setViewportSize({ width: 390, height: 844 });
    await page.locator('.st-step-page.is-phone').waitFor();
    assert.deepEqual([await focusIs(), await page.locator('.st-board-step-layer').count(), await page.locator('.st-board-step-layer').evaluate((layer) => layer.inert)],
      ['article', 1, false]);
    await page.locator('.st-step-back').click();
    await page.getByRole('article').waitFor({ state: 'detached' });

    await card(page, 'Read the wind').click();
    await page.locator('.st-step-page.is-phone').waitFor();
    await page.setViewportSize({ width: 1440, height: 960 });
    await page.locator('.st-step-page:not(.is-phone)').waitFor();
    assert.equal(await focusIs(), 'article');
    await page.keyboard.press('Escape');
    await page.getByRole('article').waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement?.classList.contains('st-board-card'));
    assert.deepEqual([await focusedName(page), await hash(page)], ['Read the wind', '#/app/sail']);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

test('Chromium: on the phone a step is a pushed page, and Back returns to the same pane, scroll and card', async () => {
  await start();
  const errors = [];
  const knots = Array.from({ length: 14 }, (_, index) => ({ id: `knot${index + 1}`, label: `Knot ${index + 1}`, prerequisites: ['solo'], color: 'plum' }));
  const page = await openRoom({ viewport: { width: 390, height: 844 }, nodes: [...learnToSailNodes, ...knots] }, errors);
  try {
    await page.getByRole('tab', { name: 'Locked, 17 steps' }).click();
    const pane = page.locator('.st-board-phone-pane.is-shown');
    await pane.evaluate((element) => { element.scrollTop = 600; });
    const scrolled = await pane.evaluate((element) => element.scrollTop);
    await card(page, 'Knot 9').click();
    const article = page.getByRole('article', { name: 'Knot 9' });
    await article.waitFor();
    assert.deepEqual([await page.locator('.st-step-back span').textContent(), await page.locator('.st-view-layer--board').evaluate((layer) => layer.inert)],
      ['Learn to sail', true]);

    await page.locator('.st-step-back').click();
    await article.waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement?.classList.contains('st-board-card'));
    assert.deepEqual([
      await page.locator('[role="tab"][aria-selected="true"]').getAttribute('aria-label'),
      await pane.evaluate((element) => element.scrollTop),
      await focusedName(page),
      await hash(page),
    ], ['Locked, 17 steps', scrolled, 'Knot 9', '#/app/sail']);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

// The phone's bar and reach band (P.05): 44px targets, and the step's verb pinned at the bottom, 54px across the column.
const phoneChrome = (page) => page.evaluate(() => {
  const bar = [...document.querySelectorAll('.st-step-bar button')].map((button) => {
    const { width, height } = button.getBoundingClientRect();
    return `${button.getAttribute('aria-label')} ${Math.round(height)}${button.matches('.st-step-back') ? '' : `x${Math.round(width)}`}`;
  });
  const band = document.querySelector('.st-step-reach-band');
  if (!band || getComputedStyle(band).display === 'none') return { bar, band: null };
  const verb = band.querySelector('.st-step-verb').getBoundingClientRect();
  return { bar, band: { verb: band.querySelector('.st-step-verb').textContent, height: Math.round(verb.height), left: Math.round(verb.left), right: Math.round(innerWidth - verb.right), bottom: Math.round(innerHeight - band.getBoundingClientRect().bottom) } };
});

test('Chromium 390: the reach band pins Complete, or Reset; a locked step and a reader have none, and it gives way while a field is written in', async () => {
  await start();
  const errors = [];
  const owner = await openRoom({ viewport: { width: 390, height: 844 }, start: '#/app/sail?step=wind' }, errors);
  const reader = await openRoom({ viewport: { width: 390, height: 844 }, editable: false, start: '#/app/sail?step=wind' }, errors);
  try {
    await owner.getByRole('article', { name: 'Read the wind' }).waitFor();
    assert.deepEqual(await phoneChrome(owner), {
      bar: ['Back to Learn to sail 44', 'Open in Graph 44x44', 'More 44x44', 'Close 44x44'],
      band: { verb: 'Complete', height: 54, left: 16, right: 16, bottom: 0 },
    });
    await owner.getByRole('button', { name: 'Add subtask', exact: true }).click();
    await owner.getByRole('textbox', { name: 'Add subtask', exact: true }).waitFor();
    assert.equal((await phoneChrome(owner)).band, null);
    await owner.keyboard.press('Escape');
    await owner.waitForFunction(() => getComputedStyle(document.querySelector('.st-step-reach-band')).display !== 'none');

    await owner.getByRole('button', { name: 'Requires', exact: false }).click();
    await owner.getByRole('link', { name: 'Name the boat parts, done' }).click();
    await owner.getByRole('article', { name: 'Name the boat parts' }).waitFor();
    assert.equal((await phoneChrome(owner)).band.verb, 'Reset');
    await owner.locator('.st-step-back').click();
    await owner.getByRole('article', { name: 'Read the wind' }).waitFor();
    await owner.evaluate(() => { location.hash = '#/app/sail?step=dock'; });
    await owner.getByRole('article', { name: 'Leave the dock' }).waitFor();
    assert.equal((await phoneChrome(owner)).band, null);

    await reader.getByRole('article', { name: 'Read the wind' }).waitFor();
    assert.deepEqual(await phoneChrome(reader), { bar: ['Back to Learn to sail 44', 'Open in Graph 44x44', 'Copy link 44x44', 'Close 44x44'], band: null });
    assert.deepEqual(errors, []);
  } finally {
    await owner.context().close();
    await reader.context().close();
  }
});

test('Chromium: a reader reads the text, its links and relations with no way to edit; Copy link stands in the bar', async () => {
  await start();
  const errors = [];
  const page = await openRoom({ viewport: { width: 1440, height: 900 }, editable: false, editingEnabled: true, permissions: ['clipboard-read', 'clipboard-write'] }, errors);
  try {
    await card(page, 'Read the wind').click();
    await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
    assert.deepEqual(await layout(page), {
      column: [432, 576],
      corner: 16,
      bar: ['Back to Learn to sail', 'Open in Graph', 'Copy link', 'Close'],
      headings: ['Read the wind', 'Related'],
      relations: ['Requires1', 'Opens1'],
    });
    assert.deepEqual(await page.evaluate(() => [
      document.querySelectorAll('.st-board-step-layer .st-step-pencil, .st-step-title-trigger, .st-step-add, .st-step-verb, .st-step-private, button.st-step-meta-kind').length,
      document.querySelector('.st-step-meta').innerText,
    ]), [0, 'Up next\n·\nSky']);
    await page.locator('.st-step-prose').click();
    assert.equal(await page.locator('.st-source-field').count(), 0);
    await page.getByRole('button', { name: 'Copy link', exact: true }).click();
    await page.waitForFunction(() => (window.calls ?? []).length > 0);
    assert.deepEqual([await calls(page), await page.evaluate(() => navigator.clipboard.readText())],
      [['notify Link copied'], 'https://windmill.test/t/sail#?step=wind']);
    assert.deepEqual(await events(page), [
      'roadmap_board_step_open {"surface":"document","column":"upNext","door":"card"}',
      'roadmap_board_step_action {"surface":"document","action":"copyLink","outcome":"ok"}',
    ]);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

test('Chromium: a stale step link leaves the URL without opening anything', async () => {
  await start();
  const errors = [];
  const context = await host.browser.newContext({ viewport: { width: 1440, height: 960 } });
  const page = await context.newPage();
  page.on('pageerror', (error) => errors.push(error.message));
  try {
    await page.goto(`${host.origin}/step-detail-test#/app/sail?step=gone`);
    await page.waitForFunction(() => window.entryReady);
    await page.evaluate((nodes) => openRoom({ nodes, completed: ['course', 'parts', 'rig'] }), learnToSailNodes);
    await page.locator('.st-board').waitFor({ state: 'attached' });
    await page.waitForFunction(() => window.location.hash === '#/app/sail');
    assert.deepEqual([await page.getByRole('article').count(), await events(page)], [0, []]);
    assert.deepEqual(errors, []);
  } finally {
    await context.close();
  }
});

const sea = { sea: [{ id: 'tide', label: 'Read the tide', prerequisites: [], color: 'sky' }] };

test('Chromium: arriving at a step link from another roadmap opens the step once its own roadmap loads, and keeps it in the URL', async () => {
  await start();
  const errors = [];
  const page = await openRoom({ viewport: { width: 1440, height: 960 }, others: sea, start: '#/app/sea' }, errors);
  try {
    await page.evaluate(() => { window.location.hash = '#/app/sail?step=wind'; });
    await page.getByRole('article', { name: 'Read the wind' }).waitFor();
    assert.deepEqual([await hash(page), await events(page)], ['#/app/sail?step=wind', ['roadmap_board_step_open {"surface":"document","column":"upNext","door":"link"}']]);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

test('Chromium: Back from another roadmap into a step link keeps the step and opens it again', async () => {
  await start();
  const errors = [];
  const page = await openRoom({ viewport: { width: 1440, height: 960 }, others: sea, start: '#/app/sail?step=wind' }, errors);
  try {
    await page.getByRole('article', { name: 'Read the wind' }).waitFor();
    await page.evaluate(() => { window.location.hash = '#/app/sea'; });
    await page.getByRole('article').waitFor({ state: 'detached' });
    await page.evaluate(() => window.history.back());
    await page.getByRole('article', { name: 'Read the wind' }).waitFor();
    assert.equal(await hash(page), '#/app/sail?step=wind');
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});
