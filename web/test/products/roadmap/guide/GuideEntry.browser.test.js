import test from 'node:test';
import assert from 'node:assert/strict';
import { chromium, webkit } from 'playwright';
import { GUIDE, events, field, guideRow, hostGuideSurfaces, open, settled, titleMenu } from './guideSurfacesHost.js';

hostGuideSurfaces({ cache: 'guide-identity-entry-test' });

const flashing = (element) => element.evaluate((entry) => entry.getAnimations().some((animation) => animation.animationName === 'wm-switcher-flash'));

for (const engine of [chromium, webkit]) {
  test(`${engine.name()}: real Tab reaches the guide at the foot of the title menu, Enter reads, and Escape returns to the title`, async () => {
    const page = await open({ band: 'tablet', above: [{ treeId: 'life', title: 'My life', text: 'Life guide' }, { treeId: 'year', title: 'My year', text: 'Year guide' }] },
      { engine, width: 744, height: 960, reducedMotion: 'reduce' });
    try {
      const tab = engine === webkit ? 'Alt+Tab' : 'Tab';
      await titleMenu(page).focus();
      await page.keyboard.press('Enter');
      const row = page.getByRole('menuitem', { name: 'Guide · 2 guides from above', exact: true });
      await row.waitFor();
      for (let press = 0; press < 12 && !await row.evaluate((button) => button === document.activeElement); press += 1) await page.keyboard.press(tab);
      await page.waitForFunction(() => getComputedStyle(document.activeElement).outlineWidth === '2px', null, { timeout: 5000 });
      assert.deepEqual(await row.evaluate((button) => ({
        focused: button === document.activeElement,
        last: [...button.closest('[role="menu"]').querySelectorAll('[role="menuitem"]')].at(-1) === button,
        hairline: button.parentElement.previousElementSibling.getAttribute('role'),
        text: button.textContent,
        ring: getComputedStyle(button).outlineWidth,
      })), { focused: true, last: true, hairline: 'separator', text: 'Guide2 guides from above', ring: '2px' });
      await page.keyboard.press('Enter');
      const note = page.getByRole('dialog', { name: 'Guide', exact: true });
      await note.waitFor();
      assert.equal(await page.getByRole('menu').count(), 0);
      assert.deepEqual(await page.locator('.st-guide-from-text').allTextContents(), ['Life guide', 'Year guide']);
      assert.equal(await field(page).count(), 0);
      await page.keyboard.press('Escape');
      await note.waitFor({ state: 'detached' });
      await page.waitForFunction(() => document.activeElement.matches('.st-roadmap-switcher [aria-haspopup="menu"]'));
      assert.deepEqual(await events(page), [{ step: 'open', door: 'menu', view: 'graph', role: 'owner', above: 'some' }]);
    } finally { await page.close(); }
  });

  test(`${engine.name()}: unknown parent status reads a stable viewer, keeps own text and offers Add only to the owner`, async () => {
    for (const own of [false, true]) for (const owner of [false, true]) {
      const page = await open({ guide: own ? GUIDE : '', aboveUnread: true, guideOwner: owner, band: own ? 'desktop' : 'tablet' },
        { engine, width: own ? 1440 : 744, height: 960, reducedMotion: 'reduce' });
      try {
        if (!own) await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'dark'));
        await titleMenu(page).focus();
        await page.keyboard.press('Enter');
        const row = page.getByRole('menuitem', { name: 'Guide · parent status unknown', exact: true });
        await row.focus();
        await page.keyboard.press('Enter');
        const note = page.getByRole('dialog', { name: owner ? 'Guide' : 'Author’s note', exact: true });
        await note.waitFor();
        assert.equal(await page.getByRole('status').textContent(), 'Parent Guide status has not been confirmed.');
        assert.equal(await field(page).count(), 0);
        assert.deepEqual(await page.locator('.st-guide-prose').allTextContents(), own ? [GUIDE] : []);
        assert.equal(await note.getByRole('button', { name: 'Add guide' }).count(), owner && !own ? 1 : 0);
        if (process.env.GUIDE_ARTIFACT_DIR && engine === chromium && owner) {
          await page.screenshot({ path: `${process.env.GUIDE_ARTIFACT_DIR}/unknown-viewer-${own ? 'own-light' : 'empty-dark'}.png` });
        }
        if (owner && !own) {
          assert.equal(await note.evaluate((dialog) => dialog.querySelector('.st-guide-add').getBoundingClientRect().top
            - dialog.querySelector('.st-guide-parent-status').getBoundingClientRect().bottom), 32);
          assert.equal(await page.locator('.st-guide-add').evaluate((button) => document.activeElement === button), true);
          await page.keyboard.press('Enter');
          await field(page).waitFor();
          await page.keyboard.type('A first guide');
          await page.keyboard.press('Control+Enter');
          await note.waitFor();
          assert.equal(await page.locator('.st-guide-prose').textContent(), 'A first guide');
          assert.deepEqual(await page.evaluate(() => window.writes), ['A first guide']);
        }
        await page.keyboard.press('Escape');
        await note.waitFor({ state: 'detached' });
        await page.waitForFunction(() => document.activeElement.matches('.st-roadmap-switcher [aria-haspopup="menu"]'));
        assert.deepEqual((await events(page))[0], { step: 'open', door: 'menu', view: 'graph', role: owner ? 'owner' : 'reader', above: 'unread' });
      } finally { await page.close(); }
    }
  });

  test(`${engine.name()}: confirmed-empty Add guide in the title menu enters writing directly through the keyboard`, async () => {
    const page = await open({}, { engine, reducedMotion: 'reduce' });
    try {
      await titleMenu(page).focus();
      await page.keyboard.press('Enter');
      await page.getByRole('menuitem', { name: 'Add guide', exact: true }).focus();
      await page.keyboard.press('Enter');
      await page.getByRole('dialog', { name: 'Add guide' }).waitFor();
      assert.equal(await field(page).evaluate((element) => element === document.activeElement), true);
      await page.keyboard.press('Escape');
      await page.waitForFunction(() => document.activeElement.matches('.st-roadmap-switcher [aria-haspopup="menu"]'));
      assert.deepEqual(await events(page), [
        { step: 'open', door: 'menu', view: 'graph', role: 'owner', above: 'none' },
        { step: 'edit', via: 'add' }, { step: 'cancel' },
      ]);
    } finally { await page.close(); }
  });

  test(`${engine.name()}: a reader's Guide icon stands only for a written guide, names itself Guide in its tooltip on hover and focus, and Escape hides the tooltip`, async () => {
    const page = await open({ guide: GUIDE, role: 'reader', band: 'tablet' }, { engine, width: 744, reducedMotion: 'reduce' });
    try {
      const icon = page.getByRole('button', { name: 'Guide', exact: true });
      await icon.hover();
      assert.equal(await page.getByRole('tooltip').textContent(), 'Guide');
      await page.mouse.move(700, 900);
      await page.getByRole('tooltip').waitFor({ state: 'detached' });
      await icon.focus();
      assert.deepEqual(await page.getByRole('tooltip').evaluate((tooltip) => {
        const bounds = tooltip.getBoundingClientRect();
        return { text: tooltip.textContent, inside: bounds.left >= 0 && bounds.right <= innerWidth };
      }), { text: 'Guide', inside: true });
      await page.keyboard.press('Escape');
      await page.getByRole('tooltip').waitFor({ state: 'detached' });
      assert.equal(await icon.evaluate((button) => button === document.activeElement), true);
      await page.keyboard.press('Enter');
      const note = page.getByRole('dialog', { name: 'Author’s note', exact: true });
      await note.waitFor();
      await page.keyboard.press('Escape');
      await note.waitFor({ state: 'detached' });
      await page.waitForFunction(() => document.activeElement.matches('.st-guide-icon'));
      assert.deepEqual(await events(page), [{ step: 'open', door: 'icon', view: 'graph', role: 'reader', above: 'none' }]);
      await page.evaluate(() => window.setElsewhere(''));
      await icon.waitFor({ state: 'detached' });
    } finally { await page.close(); }
  });
}

for (const engine of [chromium, webkit]) {
  test(`${engine.name()}: in a sub-roadmap, which has no title menu, an owner's icon is Add guide with a plus until a guide is written, then Guide`, async () => {
    const page = await open({ subtree: true, band: 'tablet' }, { engine, width: 744, reducedMotion: 'reduce' });
    try {
      const add = page.getByRole('button', { name: 'Add guide', exact: true });
      await settled(page);
      await add.hover();
      assert.deepEqual({
        menu: await titleMenu(page).count(),
        icon: await add.evaluate((button) => ({ door: button.className, glyph: button.querySelector('svg').getAttribute('class'), afterTitle: Boolean(button.closest('.st-guide-icon-seat')?.previousElementSibling?.matches('.st-roadmap-context')) })),
        tooltip: await page.getByRole('tooltip').textContent(),
      }, { menu: 0, icon: { door: 'st-guide-icon', glyph: 'lucide lucide-plus', afterTitle: true }, tooltip: 'Add guide' });
      await add.click();
      await page.getByRole('dialog', { name: 'Add guide' }).waitFor();
      assert.equal(await field(page).evaluate((element) => element === document.activeElement), true);
      await page.keyboard.type('A first guide');
      await page.keyboard.press('Control+Enter');
      await page.getByRole('dialog').waitFor({ state: 'detached' });
      const guide = page.getByRole('button', { name: 'Guide', exact: true });
      await page.waitForFunction(() => document.activeElement === document.querySelector('.st-guide-icon'));
      assert.deepEqual({
        writes: await page.evaluate(() => window.writes),
        glyph: await guide.evaluate((button) => button.querySelector('svg').getAttribute('class')),
        events: await events(page),
      }, {
        writes: ['A first guide'], glyph: 'lucide lucide-book-open',
        events: [{ step: 'open', door: 'icon', view: 'graph', role: 'owner', above: 'none' }, { step: 'edit', via: 'add' }, { step: 'save', outcome: 'saved', length: '1-500' }],
      });
    } finally { await page.close(); }
  });
}

test('a remote Guide arrival flashes the open title menu\'s guide row and a reader\'s icon once, while reduced motion and own saves stay still', async () => {
  for (const motion of ['no-preference', 'reduce']) {
    const page = await open({ guide: GUIDE }, { reducedMotion: motion });
    try {
      const row = await guideRow(page);
      assert.equal(await flashing(row), false);
      await page.evaluate(() => window.setElsewhere('A new first line.\nThe rest remains private.'));
      assert.equal(await row.locator('.st-guide-menu-row-detail').textContent(), 'A new first line.');
      assert.equal(await flashing(row), motion !== 'reduce');
      await settled(page);
      await row.click();
      await page.getByRole('button', { name: 'Edit guide' }).click();
      await field(page).fill('Saved here.');
      await page.getByRole('button', { name: 'Save', exact: true }).click();
      await page.keyboard.press('Escape');
      await page.getByRole('dialog').waitFor({ state: 'detached' });
      const saved = await guideRow(page);
      assert.equal(await saved.locator('.st-guide-menu-row-detail').textContent(), 'Saved here.');
      assert.equal(await flashing(saved), false);
    } finally { await page.close(); }
    const reader = await open({ guide: GUIDE, role: 'reader' }, { reducedMotion: motion });
    try {
      const icon = reader.locator('.st-guide-icon');
      await reader.evaluate(() => window.setElsewhere('A new first line.'));
      assert.equal(await flashing(icon), motion !== 'reduce');
    } finally { await reader.close(); }
  }
});

for (const engine of [chromium, webkit]) {
  test(`${engine.name()}: a remote clear in the unknown viewer keeps keyboard focus inside the modal`, async () => {
    for (const owner of [true, false]) for (const focusClose of [false, true]) {
      const page = await open({ guide: GUIDE, aboveUnread: true, guideOwner: owner }, { engine, reducedMotion: 'reduce' });
      try {
        await titleMenu(page).focus();
        await page.keyboard.press('Enter');
        await page.getByRole('menuitem', { name: 'Guide · parent status unknown', exact: true }).focus();
        await page.keyboard.press('Enter');
        const note = page.getByRole('dialog', { name: owner ? 'Guide' : 'Author’s note', exact: true });
        await note.waitFor();
        assert.equal(await page.locator('.st-guide-prose').evaluate((prose) => prose === document.activeElement), true);
        if (focusClose) await page.keyboard.press('Shift+Tab');
        await page.evaluate(() => window.setElsewhere(''));
        await page.locator('.st-guide-prose').waitFor({ state: 'detached' });
        assert.equal(await note.evaluate((dialog) => dialog.contains(document.activeElement)), true);
        const target = note.getByRole('button', { name: owner && !focusClose ? 'Add guide' : 'Close', exact: true });
        assert.equal(await target.evaluate((button) => button === document.activeElement), true);
        assert.equal(await page.getByRole('status').textContent(), 'Parent Guide status has not been confirmed.');
        await page.keyboard.press('Escape');
        await note.waitFor({ state: 'detached' });
        await page.waitForFunction(() => document.activeElement.matches('.st-roadmap-switcher [aria-haspopup="menu"]'));
      } finally { await page.close(); }
    }
  });

  test(`${engine.name()}: remote Guide changes preserve the active draft and its discard confirmation focus`, async () => {
    const page = await open({ guide: GUIDE, aboveUnread: true }, { engine, reducedMotion: 'reduce' });
    try {
      await titleMenu(page).focus();
      await page.keyboard.press('Enter');
      await page.getByRole('menuitem', { name: 'Guide · parent status unknown', exact: true }).focus();
      await page.keyboard.press('Enter');
      await page.getByRole('dialog', { name: 'Guide', exact: true }).waitFor();
      await page.keyboard.press('Enter');
      await field(page).waitFor();
      await page.keyboard.type(' Local draft.');
      await page.evaluate(() => window.setElsewhere(''));
      assert.equal(await field(page).evaluate((draft) => draft === document.activeElement), true);
      assert.equal(await field(page).inputValue(), `${GUIDE} Local draft.`);
      await page.keyboard.press('Escape');
      const confirmation = page.getByRole('alertdialog', { name: 'Discard draft?' });
      await confirmation.waitFor();
      await page.evaluate(() => window.setElsewhere('A replacement guide.'));
      assert.equal(await confirmation.evaluate((dialog) => dialog.contains(document.activeElement)), true);
      assert.equal(await field(page).inputValue(), `${GUIDE} Local draft.`);
    } finally { await page.close(); }
  });
}
