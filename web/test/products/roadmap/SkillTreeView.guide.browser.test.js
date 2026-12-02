import assert from 'node:assert/strict';
import { chromium, webkit } from 'playwright';
import { hostTest, openHost, startRoadmapHost } from './skillTreeViewHost.js';
import { ANONYMOUS_OWNER, STEP_DETAIL } from '../../../src/products/roadmap/copy.js';

startRoadmapHost({ browserTypes: { chromium, webkit } });

const guideEvents = (page) => page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_guide').map(({ props }) => props));
const box = (page, selector) => page.locator(selector).evaluate((element) => {
  const { left, top, right, bottom, width } = element.getBoundingClientRect();
  return { left, top, right, bottom, width };
});
// Every door the guide has: the owner's row at the foot of the title menu, a visitor's icon, and the phone rows.
const DOORS = '.st-guide-menu-row, .st-guide-icon, .st-guide-row, .st-guide-sheet-entry';
// From 744px an owner's guide is the title menu's last row: the menu opens from the title, and choosing the row closes it.
const titleMenu = (page) => page.locator('.st-roadmap-switcher [aria-haspopup="menu"]');
async function fromTitleMenu(page, name) {
  if (await titleMenu(page).getAttribute('aria-expanded') !== 'true') await titleMenu(page).click();
  await page.getByRole('menuitem', { name, exact: true }).click();
  await page.getByRole('menu').waitFor({ state: 'detached' });
}
const focusedOnTitle = (page) => page.waitForFunction(() => document.activeElement === document.querySelector('.st-roadmap-switcher [aria-haspopup="menu"]'));

hostTest('Chromium: at 1440px an owner adds and opens the Guide from the title menu on the Graph and the Board, writing through the room session', async () => {
  const { page, errors } = await openHost({ width: 1440, height: 960, shell: true });
  try {
    await titleMenu(page).waitFor();
    assert.equal(await page.locator(DOORS).count(), 0);
    await titleMenu(page).click();
    assert.deepEqual(await page.getByRole('menu').evaluate((menu) => [...menu.querySelectorAll('[role="menuitem"], [role="separator"]')]
      .slice(-2).map((part) => (part.getAttribute('role') === 'separator' ? '—' : part.getAttribute('aria-label')))), ['—', 'Add guide']);
    await fromTitleMenu(page, 'Add guide');
    await page.getByRole('dialog', { name: 'Add guide' }).waitFor();
    await page.keyboard.type('One step a week.\nA step is done on the water.');
    await page.getByRole('button', { name: 'Save' }).click();
    await page.getByRole('dialog').waitFor({ state: 'detached' });
    await focusedOnTitle(page);
    assert.equal(await page.evaluate(() => window.session.lattice.guide), 'One step a week.\nA step is done on the water.');

    const note = page.getByRole('dialog', { name: 'Guide' });
    await fromTitleMenu(page, 'Guide: One step a week.');
    await note.waitFor();
    const reading = await box(page, '.st-guide-paper');
    assert.deepEqual({ left: reading.left, top: reading.top, width: reading.width }, { left: 24, top: 24, width: 1392 });
    assert.equal(await page.locator('.st-root').evaluate((root) => Boolean(root.closest('[inert]'))), true);
    await page.getByRole('button', { name: 'Close', exact: true }).click();
    await note.waitFor({ state: 'detached' });
    await focusedOnTitle(page);

    await page.getByRole('radio', { name: 'Board', exact: true }).click();
    await page.locator('.st-board-card').first().waitFor();
    assert.equal(await page.locator(DOORS).count(), 0);
    await fromTitleMenu(page, 'Guide: One step a week.');
    await note.waitFor();
    const overBoard = await box(page, '.st-guide-paper');
    assert.deepEqual([overBoard.left, overBoard.top, overBoard.width], [24, 24, 1392]);
    await page.getByRole('button', { name: 'Close', exact: true }).click();
    await note.waitFor({ state: 'detached' });
    await focusedOnTitle(page);
    assert.deepEqual(await guideEvents(page), [
      { step: 'open', door: 'menu', view: 'graph', role: 'owner', above: 'none' },
      { step: 'edit', via: 'add' },
      { step: 'save', outcome: 'saved', length: '1-500' },
      { step: 'open', door: 'menu', view: 'graph', role: 'owner', above: 'none' },
      { step: 'open', door: 'menu', view: 'board', role: 'owner', above: 'none' },
    ]);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

for (const surface of ['tree', 'board']) {
  hostTest(`Chromium: a phone ${surface === 'tree' ? 'Graph' : 'Board'} opens its device Guide through the Roadmap sheet`, async () => {
    const { page, errors } = await openHost({ width: 390, height: 844, role: 'ghost', surface, shell: true });
    try {
      assert.equal(await page.locator(DOORS).count(), 0);
      await page.evaluate(() => window.session.setGuide('One step a week.'));
      const line = await page.getByRole('button', { name: ANONYMOUS_OWNER, exact: true }).evaluate((element) => {
        const { top, bottom } = element.getBoundingClientRect();
        return { top, bottom };
      });
      const head = await box(page, '.st-roadmap-identity');
      assert.equal(line.top, head.bottom);
      await page.getByRole('button', { name: 'Learn to sail', exact: true }).click();
      await page.getByRole('button', { name: 'Guide', exact: true }).click();
      const note = page.getByRole('dialog', { name: 'Guide', exact: true });
      assert.deepEqual(await box(page, '.st-guide-paper'), { left: 0, top: 52, right: 390, bottom: 844, width: 390 });
      if (process.env.GUIDE_ARTIFACT_DIR) await page.screenshot({ path: `${process.env.GUIDE_ARTIFACT_DIR}/phone-${surface}-guide.png` });
      await page.getByRole('button', { name: 'Edit guide' }).click();
      assert.equal(await page.locator('.st-guide-audience').textContent(), 'Only on this device until you sign in.');
      await page.getByRole('button', { name: 'Cancel', exact: true }).click();
      await note.getByRole('button', { name: 'Close', exact: true }).click();
      await note.waitFor({ state: 'detached' });
      await page.waitForFunction(() => document.activeElement.matches('.st-guide-sheet-entry'));
      assert.deepEqual(await guideEvents(page), [
        { step: 'open', door: 'sheet', view: surface === 'tree' ? 'graph' : 'board', role: 'owner', above: 'none' },
        { step: 'edit', via: 'pencil' }, { step: 'cancel' },
      ]);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('Chromium: on a phone a guide the session receives mid-edit is said in the sheet with Load latest, which takes it, and Cancel then leaves without asking', async () => {
  const { page, errors } = await openHost({ width: 390, height: 844 });
  try {
    await page.evaluate(() => window.session.setGuide('One step a week.'));
    await page.getByRole('button', { name: 'Learn to sail', exact: true }).click();
    await page.getByRole('button', { name: 'Guide', exact: true }).click();
    await page.getByRole('button', { name: 'Edit guide' }).click();
    await page.keyboard.type(' Written');
    await page.evaluate(() => window.session.setGuide('Two steps a week.'));
    const notice = page.locator('.st-guide-status');
    await notice.waitFor();
    assert.deepEqual({ said: await notice.textContent(), role: await notice.getAttribute('role'), draft: await page.locator('.st-guide-field').inputValue(), width: (await box(page, '.st-guide-status')).width },
      { said: 'Guide changed elsewhere. Save replaces the newer guide. Load latest replaces your draft.Load latest', role: 'status', draft: 'One step a week. Written', width: 358 });
    await page.getByRole('button', { name: 'Load latest' }).click();
    assert.deepEqual({ draft: await page.locator('.st-guide-field').inputValue(), said: await notice.count() }, { draft: 'Two steps a week.', said: 0 });
    await page.getByRole('button', { name: 'Cancel' }).click();
    await page.getByRole('dialog', { name: 'Guide', exact: true }).waitFor();
    assert.deepEqual({ asked: await page.getByRole('alertdialog').count(), read: await page.locator('.st-guide-prose').textContent(), guide: await page.evaluate(() => window.session.lattice.guide) },
      { asked: 0, read: 'Two steps a week.', guide: 'Two steps a week.' });
    assert.deepEqual(await guideEvents(page), [
      { step: 'open', door: 'sheet', view: 'graph', role: 'owner', above: 'none' },
      { step: 'edit', via: 'pencil' },
      { step: 'loadLatest' },
      { step: 'cancel' },
    ]);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: while the guide\'s note is being written the room\'s keys wait beneath it: with focus on Cancel, Backspace and Delete delete no selected step, ⌘A selects nothing more, and F and 0 leave the camera', async () => {
  const { page, errors } = await openHost({ width: 1440, height: 960, shell: true });
  try {
    await page.evaluate(() => window.session.setGuide('One step a week.'));
    await page.waitForFunction(() => window.session.lattice.guide === 'One step a week.');
    await page.evaluate(() => window.scene.options.onMarqueeSelect(['wind', 'dock'], false));
    await page.locator('.st-selection-bar').waitFor();
    const room = () => page.evaluate(() => ({
      steps: window.session.lattice.toTreeData().nodes.map((node) => node.id).sort(),
      selection: document.querySelector('.st-selection-bar')?.textContent ?? null,
      camera: window.cameraCalls.length,
    }));
    const before = await room();
    await fromTitleMenu(page, 'Guide: One step a week.');
    await page.getByRole('button', { name: 'Edit guide' }).click();
    await page.keyboard.type(' Written');
    await page.keyboard.press('Tab');
    assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Cancel');
    for (const key of ['Backspace', 'Delete', 'Meta+a', 'f', '0']) await page.keyboard.press(key);
    assert.deepEqual({ room: await room(), draft: await page.locator('.st-guide-field').inputValue(), note: await page.getByRole('dialog', { name: 'Edit guide' }).count() },
      { room: before, draft: 'One step a week. Written', note: 1 });
    assert.notEqual(before.selection, null);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: in a room whose session cannot take the guide, a save made with the browser offline says so and reports nothing, and Try again once back online saves', async () => {
  const { page } = await openHost({ width: 390, height: 844 });
  page.removeAllListeners('console');
  const complaints = [];
  page.on('console', (message) => {
    if (message.type() === 'error' && !message.text().startsWith('Failed to load resource')) complaints.push(message.text());
  });
  try {
    await page.evaluate(() => window.session.setGuide('One step a week.'));
    await page.getByRole('button', { name: 'Learn to sail', exact: true }).click();
    await page.getByRole('button', { name: 'Guide', exact: true }).click();
    await page.getByRole('button', { name: 'Edit guide' }).click();
    await page.keyboard.type(' Written');
    await page.evaluate(() => { window.session.setGuide = () => false; });
    const sent = [];
    let offline = true;
    await page.route('**/v1/trees/t_sail', (route) => {
      if (route.request().method() !== 'PATCH') return route.fallback();
      sent.push(JSON.parse(route.request().postData()).guide);
      return offline ? route.abort('internetdisconnected') : route.fallback();
    });
    await page.context().setOffline(true);
    await page.getByRole('button', { name: 'Save' }).click();
    const line = page.getByRole('alert');
    await line.waitFor();
    assert.deepEqual({ online: await page.evaluate(() => navigator.onLine), footer: await page.locator('.st-guide-footer').textContent(), issues: await page.evaluate(() => window.issues) },
      { online: false, footer: 'You’re offline. Try again when you’re back online.CancelTry again', issues: [] });
    offline = false;
    await page.context().setOffline(false);
    await page.getByRole('button', { name: 'Try again' }).click();
    await page.getByRole('dialog', { name: 'Guide', exact: true }).waitFor();
    assert.deepEqual({ sent, events: (await guideEvents(page)).slice(2), issues: await page.evaluate(() => window.issues) }, {
      sent: ['One step a week. Written', 'One step a week. Written'],
      events: [
        { step: 'save', outcome: 'failed', length: '1-500', reason: 'offline' },
        { step: 'retry', reason: 'offline' },
        { step: 'save', outcome: 'saved', length: '1-500' },
      ],
      issues: [],
    });
    assert.deepEqual(complaints, []);
  } finally { await page.close(); }
});

hostTest('Chromium: a reader on the app route opens the author\'s note from the row below the head on a phone and from the Guide icon from 744px, and the share route shows no guide', async () => {
  const reader = await openHost({ width: 390, height: 844, role: 'reader', appUrl: true });
  try {
    assert.equal(await reader.page.locator(DOORS).count(), 0);
    await reader.page.evaluate(() => window.session.setGuide('One step a week.'));
    await reader.page.getByRole('button', { name: 'Author’s note: One step a week.' }).click();
    await reader.page.getByRole('dialog', { name: 'Author’s note' }).waitFor();
    assert.equal(await reader.page.getByRole('button', { name: 'Edit guide' }).count(), 0);
    assert.deepEqual(await guideEvents(reader.page), [{ step: 'open', door: 'icon', view: 'graph', role: 'reader', above: 'none' }]);
    assert.deepEqual(reader.errors, []);
  } finally { await reader.page.close(); }
  const wide = await openHost({ width: 1440, height: 960, role: 'reader', appUrl: true, surface: 'board' });
  try {
    await wide.page.locator('.st-roadmap-identity h1').waitFor();
    assert.equal(await wide.page.locator(DOORS).count(), 0);
    await wide.page.evaluate(() => window.session.setGuide('One step a week.'));
    const icon = wide.page.locator('.st-roadmap-identity .st-guide-icon');
    await icon.click();
    await wide.page.getByRole('dialog', { name: 'Author’s note' }).waitFor();
    await wide.page.keyboard.press('Escape');
    await wide.page.getByRole('dialog').waitFor({ state: 'detached' });
    await wide.page.waitForFunction(() => document.activeElement === document.querySelector('.st-guide-icon'));
    assert.deepEqual(await guideEvents(wide.page), [{ step: 'open', door: 'icon', view: 'board', role: 'reader', above: 'none' }]);
    assert.deepEqual(wide.errors, []);
  } finally { await wide.page.close(); }
  for (const width of [390, 1440]) {
    const shared = await openHost({ width, height: 844, role: 'reader' });
    try {
      await shared.page.evaluate(() => window.session.setGuide('One step a week.'));
      await shared.page.waitForFunction(() => window.session.lattice.guide === 'One step a week.');
      assert.equal(await shared.page.locator(DOORS).count(), 0);
      assert.deepEqual(shared.errors, []);
    } finally { await shared.page.close(); }
  }
});

hostTest('Chromium: the note keeps its draft when the window crosses 744px in the room', async () => {
  const { page, errors } = await openHost({ width: 1024, height: 800, surface: 'board', shell: true });
  try {
    await page.evaluate(() => window.session.setGuide('One step a week.'));
    await page.waitForFunction(() => window.session.lattice.guide === 'One step a week.');
    await fromTitleMenu(page, 'Guide: One step a week.');
    await page.getByRole('button', { name: 'Edit guide' }).click();
    await page.keyboard.type(' Written');
    await page.setViewportSize({ width: 700, height: 800 });
    await page.locator('.st-guide-paper--phone').waitFor();
    assert.equal(await page.locator('.st-guide-field').inputValue(), 'One step a week. Written');
    await page.setViewportSize({ width: 1024, height: 800 });
    await page.locator('.st-guide-paper:not(.st-guide-paper--phone)').waitFor();
    assert.equal(await page.locator('.st-guide-field').inputValue(), 'One step a week. Written');
    assert.deepEqual(await guideEvents(page), [{ step: 'open', door: 'menu', view: 'board', role: 'owner', above: 'none' }, { step: 'edit', via: 'pencil' }]);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: the Guide leaves the Graph camera full-width beneath the measured identity row', async () => {
  const { page, errors } = await openHost({ width: 1440, height: 960, shell: true });
  try {
    await page.evaluate(() => window.session.setGuide('One step a week.'));
    await titleMenu(page).waitFor();
    await page.waitForFunction(() => window.cameraInsets.top === document.querySelector('.st-roadmap-identity').offsetHeight);
    const before = await page.evaluate(() => window.cameraInsets);
    assert.equal(before.left, 24);
    assert.equal(before.blocks.some((block) => block.top !== undefined), false);
    await fromTitleMenu(page, 'Guide: One step a week.');
    await page.getByRole('dialog', { name: 'Guide' }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.cameraInsets), before);
    await page.keyboard.press('Escape');
    await page.getByRole('dialog', { name: 'Guide' }).waitFor({ state: 'detached' });
    assert.deepEqual(await page.evaluate(() => window.cameraInsets), before);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: a Graph refusal stays below the identity row and its title, and the Guide\'s modal covers both', async () => {
  const { page, errors } = await openHost({ width: 1440, height: 960, shell: true });
  try {
    await page.evaluate(() => {
      const session = window.session;
      session.setGuide('One step a week.');
      session.dispatch({ kind: 'RenameNode', id: 'wind', label: 'Read gusts' });
      session.inFlight.set('fixture-refused', session.lattice.toFrame());
      session.receiveReject({ frameId: 'fixture-refused', code: 'server-error' });
    });
    await page.getByRole('alert').waitFor();
    const refusal = await box(page, '.st-graph-refusal');
    assert.equal((await box(page, '.st-roadmap-identity')).bottom <= refusal.top, true);
    await fromTitleMenu(page, 'Guide: One step a week.');
    await page.getByRole('dialog', { name: 'Guide' }).waitFor();
    assert.equal((await box(page, '.st-guide-paper')).top, 24);
    assert.equal(await page.locator('.st-graph-refusal').evaluate((element) => Boolean(element.closest('[inert]'))), true);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: an owner inside a sub-roadmap, which has no title menu, adds its first guide from the Add guide icon after the title, which then reads Guide', async () => {
  const { page, errors } = await openHost({ width: 1440, height: 960, shell: true, subtree: true, surface: 'board' });
  try {
    const add = page.locator('.st-roadmap-identity .st-guide-icon');
    await add.waitFor();
    assert.deepEqual(await page.locator('.st-roadmap-identity').evaluate((row) => ({
      menu: row.querySelectorAll('.st-roadmap-switcher').length,
      title: row.querySelector('.st-roadmap-context h1')?.textContent ?? null,
      icon: row.querySelector('.st-guide-icon').getAttribute('aria-label'),
      glyph: row.querySelector('.st-guide-icon svg').getAttribute('class'),
    })), { menu: 0, title: 'Learn to sail', icon: 'Add guide', glyph: 'lucide lucide-plus' });
    await add.click();
    await page.getByRole('dialog', { name: 'Add guide' }).waitFor();
    await page.keyboard.type('One step a week.');
    await page.getByRole('button', { name: 'Save' }).click();
    await page.getByRole('dialog').waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement === document.querySelector('.st-guide-icon'));
    assert.deepEqual({ guide: await page.evaluate(() => window.session.lattice.guide), icon: await add.getAttribute('aria-label'), events: await guideEvents(page) }, {
      guide: 'One step a week.', icon: 'Guide',
      events: [{ step: 'open', door: 'icon', view: 'board', role: 'owner', above: 'none' }, { step: 'edit', via: 'add' }, { step: 'save', outcome: 'saved', length: '1-500' }],
    });
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

for (const role of ['owner', 'reader']) {
  const door = role === 'owner' ? '.st-roadmap-switcher [aria-haspopup="menu"]' : '.st-guide-icon';
  hostTest(`Chromium: at 744px the step document keeps the ${role}'s guide door mounted and inert beneath it, and Close restores it where it stood`, async () => {
    const { page, errors } = await openHost({ width: 744, height: 1024, role, appUrl: role === 'reader', shell: role === 'owner' });
    try {
      await page.evaluate(() => window.session.setGuide('One step a week.'));
      await page.locator(door).waitFor();
      const entry = await page.locator(door).elementHandle();
      const before = await box(page, door);
      await page.evaluate(() => window.scene.activate('wind'));
      const step = page.getByRole('article', { name: 'Read the wind', exact: true });
      await step.waitFor();
      assert.equal(await step.getAttribute('aria-modal'), null);
      assert.deepEqual(await entry.evaluate((node) => ({ mounted: node.isConnected, inIdentity: !!node.closest('.st-roadmap-identity'), inert: !!node.closest('[inert]') })),
        { mounted: true, inIdentity: true, inert: true });
      assert.equal(await entry.isVisible(), false);
      await page.locator('.st-step-bar').getByRole('button', { name: STEP_DETAIL.close, exact: true }).click();
      await step.waitFor({ state: 'detached' });
      await page.locator(door).waitFor();
      assert.equal(await entry.evaluate((node, selector) => node === document.querySelector(selector) && !node.closest('[inert]'), door), true);
      assert.deepEqual(await box(page, door), before);
      if (role === 'owner') await fromTitleMenu(page, 'Guide: One step a week.');
      else await page.locator(door).click();
      await page.getByRole('dialog', { name: role === 'owner' ? 'Guide' : 'Author’s note', exact: true }).waitFor();
      assert.deepEqual(await guideEvents(page), [{ step: 'open', door: role === 'owner' ? 'menu' : 'icon', view: 'graph', role, above: 'none' }]);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('Chromium: each guide door follows the row\'s bands: a reader\'s icon after the title and above the Board in either theme, an owner\'s row in the title menu', async () => {
  const reader = await openHost({ width: 1440, height: 960, role: 'reader', appUrl: true, surface: 'board' });
  try {
    await reader.page.evaluate(() => window.session.setGuide('One step a week, on weekend sails.\nKinds: Learn and Build.'));
    for (const theme of ['light', 'dark']) for (const width of [743, 744, 1023, 1024, 1279, 1280, 1440]) {
      await reader.page.evaluate((value) => {
        document.documentElement.setAttribute('data-theme', value);
        document.querySelectorAll('[data-theme]').forEach((element) => element.setAttribute('data-theme', value));
      }, theme);
      await reader.page.setViewportSize({ width, height: 960 });
      if (width < 744) {
        await reader.page.locator('.st-roadmap-identity--phone').waitFor();
        await reader.page.locator('.st-guide-row').waitFor();
        assert.deepEqual(await reader.page.locator(DOORS).evaluateAll((doors) => doors.map((door) => ({ door: door.className, inRow: Boolean(door.closest('.st-roadmap-identity')) }))),
          [{ door: 'st-guide-row', inRow: false }]);
        continue;
      }
      await reader.page.locator('.st-roadmap-identity .st-guide-icon').waitFor();
      assert.deepEqual(await reader.page.locator('.st-roadmap-identity').evaluate((row) => {
        const icon = row.querySelector('.st-guide-icon');
        const { width: across, height: high, bottom } = icon.getBoundingClientRect();
        return {
          doors: document.querySelectorAll('.st-guide-menu-row, .st-guide-icon, .st-guide-row, .st-guide-sheet-entry').length,
          afterTitle: Boolean(icon.closest('.st-guide-icon-seat').previousElementSibling?.matches('.st-roadmap-context:has(> h1)')),
          size: [across, high],
          aboveBoard: bottom <= document.querySelector('.st-board-columns').getBoundingClientRect().top,
          fits: row.scrollWidth <= row.clientWidth,
        };
      }), { doors: 1, afterTitle: true, size: [32, 32], aboveBoard: true, fits: true }, `${theme} ${width}`);
      if (process.env.GUIDE_ARTIFACT_DIR && [744, 1024, 1440].includes(width)) {
        await reader.page.screenshot({ path: `${process.env.GUIDE_ARTIFACT_DIR}/reader-board-${width}-${theme}.png` });
      }
    }
    assert.deepEqual(reader.errors, []);
  } finally { await reader.page.close(); }
  const owner = await openHost({ width: 1440, height: 960, shell: true, surface: 'board' });
  try {
    await owner.page.evaluate(() => window.session.setGuide('One step a week.'));
    for (const width of [743, 744, 1023, 1280]) {
      await owner.page.setViewportSize({ width, height: 960 });
      if (width < 744) {
        await owner.page.locator('.st-roadmap-identity--phone').waitFor();
        assert.equal(await owner.page.locator(DOORS).count(), 0);
        continue;
      }
      await titleMenu(owner.page).click();
      assert.deepEqual(await owner.page.locator(DOORS).evaluateAll((doors) => doors.map((door) => ({ door: door.className, last: door === [...door.closest('[role="menu"]').querySelectorAll('[role="menuitem"]')].at(-1) }))),
        [{ door: 'st-guide-menu-row', last: true }], `${width}`);
      await owner.page.keyboard.press('Escape');
      await owner.page.getByRole('menu').waitFor({ state: 'detached' });
    }
    assert.deepEqual(owner.errors, []);
  } finally { await owner.page.close(); }
});

for (const browserName of ['chromium', 'webkit']) {
  hostTest(`${browserName}: the reader's Guide tooltip takes the first Escape and keeps the Graph's selected step for the second`, async () => {
    const { page, errors } = await openHost({ browserName, width: 1440, height: 960, role: 'reader', appUrl: true });
    try {
      const icon = page.locator('.st-guide-icon');
      await page.evaluate(() => window.session.setGuide('One step a week.'));
      await icon.waitFor();
      // What the room tells the scene it has selected, the one trace a reader's selection leaves.
      await page.evaluate(() => {
        window.scene.setSelection = (id) => { window.sceneSelection = id; };
        window.scene.select('wind');
      });
      await page.waitForFunction(() => window.sceneSelection === 'wind');
      for (let press = 0; press < 20 && !await icon.evaluate((entry) => entry === document.activeElement); press += 1) {
        await page.keyboard.press(browserName === 'webkit' ? 'Alt+Tab' : 'Tab');
      }
      await page.getByRole('tooltip').waitFor();
      await page.keyboard.press('Escape');
      assert.deepEqual({ tooltip: await page.getByRole('tooltip').count(), selected: await page.evaluate(() => window.sceneSelection), focused: await icon.evaluate((entry) => entry === document.activeElement) },
        { tooltip: 0, selected: 'wind', focused: true });
      await page.keyboard.press('Escape');
      await page.waitForFunction(() => window.sceneSelection == null);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });

  hostTest(`${browserName}: the reader's Guide icon stays in the tablet row beside a long title, its tooltip inside the viewport`, async () => {
    const { page, errors } = await openHost({ browserName, width: 744, height: 960, role: 'reader', appUrl: true, longTitle: true });
    try {
      const text = 'A long first-line guide that remains a valid note and must stay legible when it is displayed as a tooltip. '.repeat(5);
      await page.evaluate((guide) => window.session.setGuide(guide), text);
      const icon = page.locator('.st-guide-icon');
      await icon.waitFor();
      for (let press = 0; press < 20 && !await icon.evaluate((entry) => entry === document.activeElement); press += 1) {
        await page.keyboard.press(browserName === 'webkit' ? 'Alt+Tab' : 'Tab');
      }
      const tooltip = page.getByRole('tooltip');
      await tooltip.waitFor();
      assert.deepEqual(await tooltip.evaluate((tip) => {
        const bounds = tip.getBoundingClientRect();
        const row = document.querySelector('.st-roadmap-identity');
        const entry = document.querySelector('.st-guide-icon').getBoundingClientRect();
        return {
          text: tip.textContent, inside: bounds.left >= 0 && bounds.right <= innerWidth,
          inRow: entry.left >= row.getBoundingClientRect().left && entry.right <= row.getBoundingClientRect().right, fits: row.scrollWidth <= row.clientWidth,
        };
      }), { text: 'Guide', inside: true, inRow: true, fits: true });
      assert.equal(await icon.getAttribute('aria-label'), 'Guide');
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}
