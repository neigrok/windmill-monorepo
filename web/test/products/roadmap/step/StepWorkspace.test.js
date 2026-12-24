import test, { after } from 'node:test';
import assert from 'node:assert/strict';

import { createStepDetailHost, events, focusedName } from './stepDetailHost.js';

const host = createStepDetailHost('workspace');
after(host.close);

const filled = { subtasks: [{ id: 'flag', label: 'Watch the flag', done: true }, { id: 'turn', label: 'Try a small turn', done: false }], note: 'Watch the telltales.\n\nEase the **sail**.', links: [{ id: 'guide', url: 'https://example.com/guide', title: 'Wind guide', domain: 'example.com' }] };
const open = (width, space, extra = {}) => host.openRoom({ viewport: { width, height: 900 }, workspaces: { wind: space }, start: '#/app/sail?step=wind', ...extra }, extra.errors ?? []);
const writes = (page) => page.evaluate(() => window.writes ?? []);
const workspaceEvents = async (page) => (await events(page)).filter((line) => line.startsWith('roadmap_board_workspace') || line.includes('"editNote"'));
// The private layer as it reads: its mark, then each block's rows.
const layer = (page) => page.locator('.st-step-private').evaluate((section) => [...section.children].map((block) => {
  if (block.matches('.st-step-checklist')) return [...block.querySelectorAll('li')].map((row) => `${row.querySelector('input').checked ? '☑' : '☐'} ${row.textContent}`);
  if (block.matches('.st-step-links')) return [...block.querySelectorAll('li')].map((row) => `🔗 ${row.querySelector('a').textContent} ${row.querySelector('a').href}`);
  if (block.matches('.st-step-note')) return block.querySelector('textarea') ? `source: ${block.querySelector('textarea').value}` : `note: ${block.querySelector('.st-step-note-text').innerText}`;
  return block.textContent;
}));

test('the private layer sits under one Only you mark, after the shared text; with nothing in it, three quiet Add rows', async () => {
  await host.start();
  const errors = [];
  const empty = await open(1440, { subtasks: [], note: '', links: [] }, { errors });
  const full = await open(1440, filled, { errors });
  try {
    assert.deepEqual(await layer(empty), ['Only you', 'Add subtask', 'Add note', 'Add link']);
    assert.deepEqual(await layer(full), ['Only you', ['☑ Watch the flag', '☐ Try a small turn'], 'Add subtask', 'note: Watch the telltales.\n\nEase the sail.', ['🔗 Wind guide https://example.com/guide'], 'Add link']);
    assert.deepEqual(await full.evaluate(() => {
      const text = document.querySelector('.st-step-text').getBoundingClientRect();
      const section = document.querySelector('.st-step-private').getBoundingClientRect();
      const probe = document.createElement('span');
      probe.style.color = 'var(--text-secondary)';
      document.body.append(probe);
      const secondary = getComputedStyle(probe).color;
      probe.remove();
      const box = getComputedStyle(document.querySelector('.st-step-check:not(.is-done) .st-step-check-box'));
      return [Math.round(section.top - text.bottom), document.querySelectorAll('.st-step-private h3').length, box.borderTopColor === secondary];
    }), [48, 1, true]);
    assert.deepEqual(errors, []);
  } finally {
    await empty.context().close();
    await full.context().close();
  }
});

for (const width of [390, 1440]) {
  test(`Chromium ${width}: a subtask checks by its whole row, adds in place and keeps adding, and goes by its ×`, async () => {
    await host.start();
    const errors = [];
    const page = await open(width, filled, { errors });
    try {
      const row = page.locator('.st-step-check', { hasText: 'Try a small turn' });
      assert.equal(Math.round((await row.locator('label').boundingBox()).height), width < 744 ? 44 : 40);
      await row.locator('.st-step-check-label').click();
      await page.getByRole('button', { name: 'Add subtask', exact: true }).click();
      const input = page.getByRole('textbox', { name: 'Add subtask', exact: true });
      await input.fill('Tack twice');
      await input.press('Enter');
      await input.fill('Gybe once');
      await input.press('Enter');
      await input.press('Escape');
      await input.waitFor({ state: 'detached' });
      await page.waitForFunction(() => document.activeElement.textContent === 'Add subtask');
      const flag = page.locator('.st-step-check', { hasText: 'Watch the flag' });
      await flag.locator('input').focus();
      await flag.getByRole('button', { name: 'Remove subtask' }).click();
      assert.deepEqual((await layer(page))[1], ['☑ Try a small turn', '☐ Tack twice', '☐ Gybe once']);
      assert.deepEqual(await writes(page), [
        { action: 'onToggleSubtask', nodeId: 'wind', value: 'turn' },
        { action: 'onAddSubtask', nodeId: 'wind', value: 'Tack twice' },
        { action: 'onAddSubtask', nodeId: 'wind', value: 'Gybe once' },
        { action: 'onDeleteSubtask', nodeId: 'wind', value: 'flag' },
      ]);
      assert.deepEqual(await workspaceEvents(page), ['subtaskToggle', 'subtaskAdd', 'subtaskAdd', 'subtaskDelete'].map((action) => `roadmap_board_workspace {"action":"${action}"}`));
      assert.deepEqual(errors, []);
    } finally { await page.context().close(); }
  });
}

test('Chromium: the note edits in place as its source; Done, Escape, ⌘↵ and a press away each save once, and an unchanged source saves nothing', async () => {
  await host.start();
  const errors = [];
  const page = await open(1440, filled, { errors });
  const source = page.getByRole('textbox', { name: 'Note', exact: true });
  try {
    await page.locator('.st-step-note-text').click();
    assert.deepEqual([await source.inputValue(), await focusedName(page)], [filled.note, 'Note']);
    await page.getByRole('button', { name: 'Done', exact: true }).click();
    await source.waitFor({ state: 'detached' });
    assert.deepEqual(await writes(page), []);

    const finishes = [
      ['done', () => page.getByRole('button', { name: 'Done', exact: true }).click()],
      ['escape', () => page.keyboard.press('Escape')],
      ['key', () => page.keyboard.press('ControlOrMeta+Enter')],
      ['away', () => page.locator('.st-step-title').click()],
    ];
    for (const [how, finish] of finishes) {
      await page.getByRole('button', { name: 'Edit note', exact: true }).focus();
      await page.keyboard.press('Enter');
      await source.fill(`Ease the sail (${how}).`);
      await finish();
      await source.waitFor({ state: 'detached' });
      assert.equal(await page.locator('.st-step-note-text').innerText(), `Ease the sail (${how}).`);
      if (how !== 'away') await page.waitForFunction(() => document.activeElement.getAttribute('aria-label') === 'Edit note');
    }
    assert.deepEqual((await writes(page)).map((write) => write.value), [
      { opened: filled.note, text: 'Ease the sail (done).' },
      { opened: 'Ease the sail (done).', text: 'Ease the sail (escape).' },
      { opened: 'Ease the sail (escape).', text: 'Ease the sail (key).' },
      { opened: 'Ease the sail (key).', text: 'Ease the sail (away).' },
    ]);
    assert.equal(await page.getByRole('article', { name: 'Read the wind' }).count(), 1);
    assert.deepEqual(await workspaceEvents(page), [
      'roadmap_board_step_action {"surface":"document","action":"editNote"}',
      ...['done', 'escape', 'key', 'away'].flatMap(() => ['roadmap_board_step_action {"surface":"document","action":"editNote"}', 'roadmap_board_workspace {"action":"noteSave"}']),
    ]);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

test('Chromium: a note changed elsewhere while its source is open is never written over by an untouched source, and a changed one is saved over the note it opened on', async () => {
  await host.start();
  const errors = [];
  const page = await open(1440, filled, { errors });
  try {
    await page.locator('.st-step-note-text').click();
    await page.evaluate((space) => window.setWorkspace('wind', { ...space, note: 'Changed on another device.' }), filled);
    await page.getByRole('button', { name: 'Done', exact: true }).click();
    await page.getByRole('textbox', { name: 'Note', exact: true }).waitFor({ state: 'detached' });
    assert.deepEqual([await writes(page), await page.locator('.st-step-note-text').innerText()], [[], 'Changed on another device.']);

    await page.locator('.st-step-note-text').click();
    await page.evaluate((space) => window.setWorkspace('wind', { ...space, note: 'Changed again elsewhere.' }), filled);
    await page.getByRole('textbox', { name: 'Note', exact: true }).fill('Changed on another device. And here.');
    await page.getByRole('button', { name: 'Done', exact: true }).click();
    await page.getByRole('textbox', { name: 'Note', exact: true }).waitFor({ state: 'detached' });
    assert.deepEqual((await writes(page)).map((write) => write.value), [{ opened: 'Changed on another device.', text: 'Changed on another device. And here.' }]);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

test('Chromium 390: Add note opens an empty source; leaving the page with it open keeps what was written', async () => {
  await host.start();
  const errors = [];
  const page = await open(390, { subtasks: [], note: '', links: [] }, { errors, start: '#/app/sail' });
  try {
    await page.evaluate(() => { location.hash = '#/app/sail?step=wind'; });
    await page.getByRole('button', { name: 'Add note', exact: true }).click();
    const source = page.getByRole('textbox', { name: 'Note', exact: true });
    await source.fill('Kept as the page leaves');
    assert.equal(await page.locator('.st-step-reach-band').evaluate((band) => getComputedStyle(band).display), 'none');
    await page.goBack();
    await page.getByRole('article').waitFor({ state: 'detached' });
    assert.deepEqual(await writes(page), [{ action: 'onSetNote', nodeId: 'wind', value: { opened: '', text: 'Kept as the page leaves' } }]);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

test('Chromium: a personal link adds in place with its address and text, opens in a new tab, and goes by its ×', async () => {
  await host.start();
  const errors = [];
  const page = await open(1440, filled, { errors });
  try {
    await page.getByRole('button', { name: 'Add link', exact: true }).click();
    const form = page.getByRole('form', { name: 'Add link' });
    assert.equal(await page.evaluate(() => document.activeElement.type), 'url');
    await form.getByLabel('URL').fill('javascript:alert(1)');
    assert.equal(await form.getByRole('button', { name: 'Apply' }).isDisabled(), true);
    await form.getByLabel('URL').fill('https://example.com/tides');
    await form.getByLabel('Text').fill('Tide tables');
    await form.getByRole('button', { name: 'Apply' }).click();
    await form.waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement.textContent === 'Add link');
    await page.getByRole('button', { name: 'Add link', exact: true }).click();
    await page.keyboard.press('Escape');
    await form.waitFor({ state: 'detached' });
    const links = page.locator('.st-step-private .st-step-link');
    assert.deepEqual(await links.evaluateAll((anchors) => anchors.map((anchor) => [anchor.textContent, anchor.target, anchor.rel])),
      [['Wind guide', '_blank', 'noopener noreferrer'], ['Tide tables', '_blank', 'noopener noreferrer']]);
    await page.locator('.st-step-private .st-step-link-row', { hasText: 'Wind guide' }).hover();
    await page.locator('.st-step-private .st-step-link-row', { hasText: 'Wind guide' }).getByRole('button', { name: 'Remove link' }).click();
    assert.deepEqual((await writes(page)).map(({ action, value }) => [action, typeof value === 'string' ? value : value.url]),
      [['onAddLink', 'https://example.com/tides'], ['onDeleteLink', 'guide']]);
    assert.deepEqual(await workspaceEvents(page), ['roadmap_board_workspace {"action":"linkAdd"}', 'roadmap_board_workspace {"action":"linkDelete"}']);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

test('Chromium: on a phone a checked subtask is said in the toast with its Undo, which unchecks it; unchecking says nothing, and a desktop says nothing', async () => {
  await host.start();
  const errors = [];
  const phone = await open(390, filled, { errors });
  const desktop = await open(1440, filled, { errors });
  try {
    await phone.locator('.st-step-check-label', { hasText: 'Try a small turn' }).click();
    const toast = phone.locator('.st-board-toast');
    await toast.waitFor();
    assert.equal(await toast.innerText(), 'Try a small turn checked\nUndo');
    await toast.getByRole('button', { name: 'Undo' }).click();
    await toast.waitFor({ state: 'detached' });
    await phone.locator('.st-step-check-label', { hasText: 'Watch the flag' }).click();
    assert.deepEqual([(await layer(phone))[1], await phone.locator('.st-board-toast').count()], [['☐ Watch the flag', '☐ Try a small turn'], 0]);
    assert.deepEqual(await workspaceEvents(phone), ['subtaskToggle', 'undo', 'subtaskToggle'].map((action) => `roadmap_board_workspace {"action":"${action}"}`));

    await desktop.locator('.st-step-check-label', { hasText: 'Try a small turn' }).click();
    await desktop.locator('.st-step-check.is-done', { hasText: 'Try a small turn' }).waitFor();
    assert.equal(await desktop.locator('.st-board-toast').count(), 0);
    assert.deepEqual(errors, []);
  } finally {
    await phone.context().close();
    await desktop.context().close();
  }
});

test('a row removed by its × hands focus to the next row\'s ×, and the last one to its list\'s Add row', async () => {
  await host.start();
  const errors = [];
  const page = await open(1440, {
    subtasks: [{ id: 'a', label: 'Check the forecast', done: false }, { id: 'b', label: 'Pack a spare line', done: false }],
    note: '', links: [{ id: 'guide', url: 'https://example.com/guide', title: 'Wind guide', domain: 'example.com' }],
  }, { errors });
  const focusedRow = () => page.evaluate(() => {
    const active = document.activeElement;
    return `${active.closest('li')?.textContent ?? ''} ${active.getAttribute('aria-label') ?? active.textContent}`.trim();
  });
  try {
    await page.locator('[data-subtask="a"] .st-step-row-remove').focus();
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => !document.querySelector('[data-subtask="a"]'));
    const afterFirst = await focusedRow();
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => !document.querySelector('[data-subtask="b"]'));
    const afterLast = await focusedRow();
    await page.locator('[data-link="guide"] .st-step-row-remove').focus();
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => !document.querySelector('[data-link="guide"]'));
    assert.deepEqual([afterFirst, afterLast, await focusedRow()], ['Pack a spare line Remove subtask', 'Add subtask', 'Add link']);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});
