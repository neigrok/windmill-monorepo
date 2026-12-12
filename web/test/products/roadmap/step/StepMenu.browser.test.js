import test, { after } from 'node:test';
import assert from 'node:assert/strict';

import { createStepDetailHost, calls, card, events, focusedName, learnToSailNodes } from './stepDetailHost.js';

const host = createStepDetailHost('menu');
const { start, openRoom } = host;
after(host.close);

const items = (page) => page.getByRole('menuitem').allTextContents();

test('Chromium: ⋯ holds Copy link and Delete step from 1024px; a phone gets them as a bottom sheet with Select; the arrows walk it and Escape returns to ⋯', async () => {
  await start();
  const errors = [];
  const desktop = await openRoom({ viewport: { width: 1440, height: 960 }, permissions: ['clipboard-read', 'clipboard-write'], start: '#/app/sail?step=wind' }, errors);
  const phone = await openRoom({ viewport: { width: 390, height: 844 }, start: '#/app/sail' }, errors);
  try {
    await desktop.getByRole('button', { name: 'More', exact: true }).click();
    assert.deepEqual([await items(desktop), await focusedName(desktop), await desktop.locator('.st-step-menu-list').evaluate((menu) => Math.round(menu.getBoundingClientRect().width))],
      [['Copy link', 'Delete step'], 'Copy link', 248]);
    await desktop.keyboard.press('ArrowDown');
    assert.equal(await focusedName(desktop), 'Delete step');
    await desktop.keyboard.press('ArrowDown');
    assert.equal(await focusedName(desktop), 'Copy link');
    await desktop.keyboard.press('Escape');
    await desktop.getByRole('menu').waitFor({ state: 'detached' });
    assert.equal(await focusedName(desktop), 'More');
    await desktop.getByRole('button', { name: 'More', exact: true }).click();
    await desktop.keyboard.press('Enter');
    await desktop.waitForFunction(() => (window.calls ?? []).length > 0);
    assert.deepEqual([await calls(desktop), await desktop.evaluate(() => navigator.clipboard.readText()), await focusedName(desktop)],
      [['notify Link copied'], 'https://windmill.test/t/sail#?step=wind', 'More']);

    await phone.evaluate((nodes) => { window.location.hash = '#/app/sail?step=wind'; }, learnToSailNodes);
    await phone.getByRole('article', { name: 'Read the wind' }).waitFor();
    await phone.getByRole('button', { name: 'More', exact: true }).click();
    const sheet = phone.locator('.st-step-sheet');
    await sheet.waitFor();
    assert.deepEqual([await items(phone), await sheet.evaluate((element) => {
      const box = element.getBoundingClientRect();
      return [box.left, Math.round(innerWidth - box.right), Math.round(innerHeight - box.bottom)];
    })], [['Copy link', 'Delete step'], [0, 0, 0]]);
    await phone.locator('.st-step-sheet-scrim').click({ position: { x: 20, y: 20 } });
    await sheet.waitFor({ state: 'detached' });
    assert.deepEqual(errors, []);
  } finally {
    await desktop.context().close();
    await phone.context().close();
  }
});

test('Chromium 390: the sheet offers Select where Board selection is open, and Select hands the step to the Board once', async () => {
  await start();
  const page = await host.browser.newPage({ viewport: { width: 390, height: 844 } });
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  try {
    await page.goto(`${host.origin}/step-detail-test#/app/sail?step=wind`);
    await page.waitForFunction(() => window.entryReady);
    await page.evaluate((nodes) => window.openRoom({ nodes, completed: ['course', 'parts', 'rig'], selectable: true }), learnToSailNodes);
    await page.getByRole('button', { name: 'More', exact: true }).click();
    assert.deepEqual(await items(page), ['Copy link', 'Select', 'Delete step']);
    await page.getByRole('menuitem', { name: 'Select', exact: true }).click();
    await page.getByRole('menu').waitFor({ state: 'detached' });
    assert.deepEqual(await calls(page), ['select wind']);
    assert.deepEqual(await events(page), [
      'roadmap_board_step_open {"surface":"document","column":"upNext","door":"link"}',
      'roadmap_board_step_action {"surface":"document","action":"select"}',
    ]);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

test('Chromium: a reader has no ⋯; an owner with no link to share has no Copy link; the sole root has no Delete step, and one of several roots does', async () => {
  await start();
  const errors = [];
  const reader = await openRoom({ viewport: { width: 1440, height: 960 }, editable: false, start: '#/app/sail?step=wind' }, errors);
  const unlinked = await openRoom({ viewport: { width: 1440, height: 960 }, linked: false, start: '#/app/sail?step=wind' }, errors);
  try {
    await reader.getByRole('article', { name: 'Read the wind' }).waitFor();
    assert.equal(await reader.getByRole('button', { name: 'More', exact: true }).count(), 0);
    await unlinked.getByRole('button', { name: 'More', exact: true }).click();
    assert.deepEqual(await items(unlinked), ['Delete step']);
    assert.deepEqual(errors, []);
  } finally {
    await reader.context().close();
    await unlinked.context().close();
  }
  for (const extraRoot of [false, true]) {
    const nodes = extraRoot ? [...learnToSailNodes, { id: 'another', label: 'Another beginning', prerequisites: [], color: 'sky' }] : learnToSailNodes;
    const page = await openRoom({ viewport: { width: 1440, height: 960 }, nodes, start: '#/app/sail?step=course' }, errors);
    try {
      await page.getByRole('button', { name: 'More', exact: true }).click();
      assert.deepEqual(await items(page), extraRoot ? ['Copy link', 'Delete step'] : ['Copy link']);
      assert.deepEqual(errors, []);
    } finally { await page.context().close(); }
  }
});

for (const viewport of [{ width: 1440, height: 960 }, { width: 390, height: 844 }]) {
  test(`Chromium ${viewport.width}: Delete's question stands anchored to ⋯ or as a bottom sheet with Cancel the widest, makes the rest inert, and cancels on Escape and Cancel without writing`, async () => {
    await start();
    const errors = [];
    const page = await openRoom({ viewport, start: '#/app/sail?step=wind' }, errors);
    try {
      const ask = async () => {
        await page.getByRole('button', { name: 'More', exact: true }).click();
        await page.getByRole('menuitem', { name: 'Delete step' }).click();
        return page.getByRole('alertdialog', { name: 'Delete Read the wind?' });
      };
      const question = await ask();
      const shape = await question.evaluate((dialog) => {
        const box = dialog.getBoundingClientRect();
        const more = document.querySelector('[aria-label="More"]').getBoundingClientRect();
        const [cancel, remove] = [...dialog.querySelectorAll('button')].map((button) => button.getBoundingClientRect());
        return {
          text: dialog.textContent,
          place: innerWidth < 744 ? [box.left, Math.round(innerWidth - box.right), Math.round(innerHeight - box.bottom)] : [Math.round(box.width), Math.round(box.top - more.bottom), Math.round(more.right - box.right)],
          cancelWidest: cancel.width > remove.width,
          heights: [cancel.height, remove.height].map(Math.round),
          inert: [...document.querySelectorAll('.st-step-back, article, [aria-label="Close"]')].every((element) => element.closest('[inert]')),
          focus: document.activeElement.textContent,
        };
      });
      assert.deepEqual(shape, {
        text: 'Delete Read the wind?Removes this step · 1 branch resplicesCancelDelete',
        place: viewport.width < 744 ? [0, 0, 0] : [320, 4, 0],
        cancelWidest: viewport.width < 744 ? true : shape.cancelWidest,
        heights: viewport.width < 744 ? [51, 51] : [35, 35],
        inert: true,
        focus: 'Cancel',
      });
      await page.keyboard.press('Escape');
      await question.waitFor({ state: 'detached' });
      assert.equal(await focusedName(page), 'More');
      await (await ask()).getByRole('button', { name: 'Cancel' }).click();
      await question.waitFor({ state: 'detached' });
      assert.deepEqual([await focusedName(page), await page.getByRole('article').count(), await calls(page)], ['More', 1, []]);
      assert.deepEqual(errors, []);
    } finally { await page.context().close(); }
  });
}

for (const viewport of [{ width: 1440, height: 960 }, { width: 390, height: 844 }]) {
  test(`Chromium ${viewport.width}: deleting a step that owns a subtree says the subtree goes too, and where steps elsewhere open it or a subtree under it, that they will show Not found`, async () => {
    await start();
    const errors = [];
    const nodes = learnToSailNodes.map((node) => (node.id === 'wind' ? { ...node, subtree: { id: 't_wind', done: 2, total: 5, state: 'open' } } : node));
    const opener = (treeId, title, steps, subtrees = false) => ({ treeId, title, steps, subtrees });
    const asked = [];
    for (const openers of [{ t_wind: [opener('t_holidays', 'Holidays', 1), opener('t_work', 'Work', 2)] }, { t_wind: [] }, { t_wind: [opener('t_gone', null, 1)] },
      { t_wind: [opener('t_holidays', 'Holidays', 1), opener('t_work', 'Work', 2, true)] }, { t_wind: [opener('t_holidays', 'Holidays', 1, true)] }]) {
      const page = await openRoom({ viewport, nodes, openers, start: '#/app/sail?step=wind' }, errors);
      try {
        await page.getByRole('button', { name: 'More', exact: true }).click();
        await page.getByRole('menuitem', { name: 'Delete step' }).click();
        const question = page.getByRole('alertdialog', { name: 'Delete Read the wind?' });
        asked.push(await question.evaluate((dialog) => ({
          lines: [...dialog.querySelectorAll('p')].map((line) => line.textContent),
          described: document.getElementById(dialog.getAttribute('aria-describedby')).textContent,
          neutral: [...dialog.querySelectorAll('.st-step-confirm-openers')].map((line) => getComputedStyle(line).backgroundColor !== getComputedStyle(dialog).backgroundColor),
        })));
        await question.getByRole('button', { name: 'Cancel' }).click();
        await question.waitFor({ state: 'detached' });
        assert.deepEqual(await calls(page), []);
      } finally { await page.context().close(); }
    }
    const cost = 'Removes this step and its subtree · 1 branch resplices';
    assert.deepEqual(asked, [
      { lines: [cost, '3 steps that open it, in Holidays and Work, will show Not found'], described: `${cost}3 steps that open it, in Holidays and Work, will show Not found`, neutral: [true] },
      { lines: [cost], described: cost, neutral: [] },
      { lines: [cost, 'The step that opens it, in another of your trees, will show Not found'], described: `${cost}The step that opens it, in another of your trees, will show Not found`, neutral: [true] },
      { lines: [cost, '3 steps that open it or its subtrees, in Holidays and Work, will show Not found'],
        described: `${cost}3 steps that open it or its subtrees, in Holidays and Work, will show Not found`, neutral: [true] },
      { lines: [cost, 'The step that opens one of its subtrees, in Holidays, will show Not found'],
        described: `${cost}The step that opens one of its subtrees, in Holidays, will show Not found`, neutral: [true] },
    ]);
    assert.deepEqual(errors, []);
  });
}

test('Chromium: Delete hands focus to the card in view nearest the deleted one, drops the step from the URL, and restoring the step reopens nothing', async () => {
  await start();
  const errors = [];
  const page = await openRoom({ viewport: { width: 1440, height: 960 } }, errors);
  try {
    await card(page, 'Read the wind').click();
    await page.getByRole('button', { name: 'More', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Delete step' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Delete', exact: true }).click();
    await page.getByRole('article').waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement?.matches('.st-board-card'));
    await page.locator('.st-board-card[tabindex="0"]').filter({ hasText: 'Tie a bowline' }).waitFor();
    assert.deepEqual(await page.evaluate(() => [document.activeElement.closest('[data-column]').dataset.column, document.activeElement.dataset.stepId, document.activeElement.tabIndex, Boolean(document.activeElement.closest('[inert]')), location.hash]),
      ['upNext', 'bowline', 0, false, '#/app/sail']);
    await page.evaluate(() => restoreSteps());
    await card(page, 'Read the wind').waitFor();
    assert.deepEqual([await page.getByRole('article').count(), await calls(page), (await events(page)).filter((line) => line.startsWith('roadmap_board_step'))], [0, ['delete wind'], [
      'roadmap_board_step_open {"surface":"document","column":"upNext","door":"card"}',
      'roadmap_board_step_action {"surface":"document","action":"delete"}',
    ]]);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

for (const moveFocus of [false, true]) {
  test(`Chromium: deleting the phone pane's last card focuses its segment during regroup${moveFocus ? ' without stealing a later focus move' : ' then retains its column'}`, async () => {
    await start();
    const errors = [];
    const nodes = learnToSailNodes.filter((step) => !['bowline', 'solo'].includes(step.id));
    const page = await openRoom({ viewport: { width: 390, height: 844 }, nodes }, errors);
    try {
      await card(page, 'Read the wind').click();
      await page.getByRole('button', { name: 'More', exact: true }).click();
      await page.getByRole('menuitem', { name: 'Delete step' }).click();
      const time = new Date('2026-11-02T12:00:00Z');
      await page.clock.install({ time: new Date(time.getTime() - 60000) });
      await page.clock.pauseAt(time);
      await page.getByRole('alertdialog').getByRole('button', { name: 'Delete', exact: true }).evaluate((button) => button.click());
      await page.getByRole('article').waitFor({ state: 'detached' });
      await page.clock.runFor(32);
      assert.deepEqual(await page.evaluate(() => [
        document.activeElement.matches('.st-board-phone-segment'),
        document.activeElement.getAttribute('aria-selected'),
      ]), [true, 'true']);
      if (moveFocus) await page.getByRole('searchbox', { name: 'Find a step' }).focus();
      await page.clock.runFor(800);
      if (moveFocus) {
        assert.equal(await page.evaluate(() => document.activeElement.matches('.st-board-find-input')), true);
      } else {
        assert.equal(await page.evaluate(() => document.activeElement.matches('.st-board-phone-segment')), true);
      }
      assert.deepEqual(errors, []);
    } finally { await page.context().close(); }
  });
}
