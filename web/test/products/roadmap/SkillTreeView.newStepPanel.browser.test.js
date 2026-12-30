// The panel a step just added on the Graph is named in, the tablet's from 744px and the desktop's from 1024px, in the
// whole room and under presses as long as a person's.

import assert from 'node:assert/strict';
import { chromium, webkit } from 'playwright';
import { ChangeStep } from '../../../src/products/roadmap/domain/steps.js';
import { hostTest, landed, openHost, pulled, startRoadmapHost, TREE } from './skillTreeViewHost.js';

startRoadmapHost({ browserTypes: { chromium, webkit } });

const openPanel = (page) => page.locator('.st-detail-panel--open');
const press = (page, role, name) => openPanel(page).getByRole(role, { name, exact: true }).click({ delay: 100 });
const pressCanvas = (page) => page.locator('canvas[data-graph-focus]').click({ position: { x: 200, y: 600 }, delay: 100 });

// A step added after Choose a course, which is done, by the way each width has: the step page's menu, the canvas's +. The
// name's field has the focus as it comes into the document, so no letter typed at the sight of it goes elsewhere, and the
// room has nothing to scroll to while the panel still stands off its edge, so no focus and no letter moves the canvas.
async function addStep(page, width) {
  await page.evaluate(() => {
    const nameField = () => document.querySelector('.st-detail-panel--open [placeholder="Name this step"]');
    const previous = nameField();
    window.arrival = null;
    new MutationObserver((_changes, observer) => {
      const field = nameField();
      if (!field || field === previous) return;
      observer.disconnect();
      const room = document.querySelector('.st-root');
      window.arrival = { focused: document.activeElement === field, scrollable: room.scrollWidth - room.clientWidth };
    }).observe(document.body, { childList: true, subtree: true });
  });

  if (width < 1024) {
    await page.evaluate(() => {
      const now = () => { const panel = document.querySelector('.st-detail-panel--open'); return { panels: [...document.querySelectorAll('.st-detail-panel, [role=article], [role=dialog]')].map((one) => `${one.className} ${one.getAttribute('aria-label')}`), said: panel?.innerText.slice(0, 160) ?? null, field: panel?.querySelector('input,textarea')?.value ?? null, more: !!document.querySelector('[aria-label=More]'), selected: [...(window.scene.selectedIds ?? [])], steps: window.session.treeData().nodes.map(({ id, label }) => `${id}:${label}`).length, focus: document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.tagName }; };
      window.story ??= [];
      window.story.push({ type: 'add', t: Math.round(performance.now()), ...now() });
      if (!window.looking) {
        window.looking = true;
        let last = '';
        const look = () => { const said = JSON.stringify(now()); if (said !== last) { last = said; window.story.push({ type: 'frame', t: Math.round(performance.now()), ...JSON.parse(said) }); } requestAnimationFrame(look); };
        look();
      }
    });
    await page.evaluate(() => window.editTap(0, 0, 'course'));
    try { await page.getByRole('button', { name: 'More', exact: true }).click(); } catch (error) {
      for (const line of await page.evaluate(() => window.story)) console.log(`STORY ${JSON.stringify(line)}`);
      throw error;
    }
    await page.getByRole('menuitem', { name: 'Add step', exact: true }).click();
  } else {
    await page.evaluate(() => window.scene.options.onCreateChild('course'));
  }
  await openPanel(page).getByPlaceholder('Name this step', { exact: true }).waitFor();
  assert.deepEqual(await page.evaluate(() => window.arrival), { focused: true, scrollable: 0 });
}

// The steps added, by name, with the names of the steps each leads to.
const added = () => {
  const { nodes } = window.session.treeData();
  return nodes.filter(({ id }) => !['course', 'wind', 'dock'].includes(id)).map(({ id, label, color }) => ({
    label, color, leadsTo: nodes.filter(({ prerequisites }) => prerequisites.includes(id)).map((next) => next.label),
  })).sort((one, other) => (one.label < other.label ? -1 : 1));
};

for (const browserName of ['chromium', 'webkit']) {
  hostTest(`${browserName}: whichever control of the tablet's panel is pressed with a name typed, the name is saved, the press does its thing and the panel stays; a finger's tap on the canvas saves it too`, async () => {
    const { page, errors } = await openHost({ browserName, width: 820, height: 1180 });
    try {
      await addStep(page, 820);
      await page.keyboard.type('Splice an eye into the old mooring line before the first tide');
      await press(page, 'button', 'Mark done');
      await openPanel(page).getByRole('button', { name: 'Mark not done', exact: true }).waitFor();

      await addStep(page, 820);
      await page.keyboard.type('Read the tide table');
      await press(page, 'radio', 'Sky');
      await openPanel(page).getByRole('radio', { name: 'Sky', exact: true, checked: true }).waitFor();

      await addStep(page, 820);
      await page.keyboard.type('Check the fenders');
      await press(page, 'button', 'Connect');
      await page.getByText('Tap the step Check the fenders unlocks', { exact: false }).waitFor();
      await page.evaluate(() => window.editTap(0, 0, 'dock'));
      await openPanel(page).getByRole('button', { name: 'Connect', exact: true }).waitFor();

      await addStep(page, 820);
      await page.keyboard.type('Coil the lines');
      await press(page, 'button', 'Add step');
      await landed(page, added, [
        { label: '', color: 'terracotta', leadsTo: [] },
        { label: 'Check the fenders', color: 'terracotta', leadsTo: ['Leave the dock'] },
        { label: 'Coil the lines', color: 'terracotta', leadsTo: [''] },
        { label: 'Read the tide table', color: 'sky', leadsTo: [] },
        { label: 'Splice an eye into the old mooring line before the first tide', color: 'terracotta', leadsTo: [] },
      ]);

      await page.waitForFunction(() => document.querySelector('.st-detail-panel--open [placeholder="Name this step"]')?.value === '');
      await page.keyboard.type('Stow the lines');
      await page.evaluate(() => window.editTap(0, 0, null));
      await openPanel(page).waitFor({ state: 'detached' });
      await page.waitForFunction(() => window.session.treeData().nodes.some(({ label }) => label === 'Stow the lines'));
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });

  hostTest(`${browserName}: a kind pressed in the desktop's panel is taken with the name typed, which holds its place as it is saved; a press outside the panel closes it, then or at once, and so does Enter`, async () => {
    const { page, errors } = await openHost({ browserName, width: 1440 });
    try {
      await addStep(page, 1440);
      await page.keyboard.type('Splice an eye into the old mooring line before the first tide');
      await page.evaluate(() => {
        const field = document.querySelector('.st-detail-panel--open [placeholder="Name this step"]');
        window.fieldHeights = [];
        new ResizeObserver(() => window.fieldHeights.push(field.offsetHeight)).observe(field);
      });
      await press(page, 'radio', 'Sky');
      await openPanel(page).getByRole('radio', { name: 'Sky', exact: true, checked: true }).waitFor();
      assert.equal(await page.evaluate(() => window.fieldHeights.length), 1);
      await pressCanvas(page);
      await openPanel(page).waitFor({ state: 'detached' });

      await addStep(page, 1440);
      await page.keyboard.type('Read the tide table');
      await pressCanvas(page);
      await openPanel(page).waitFor({ state: 'detached' });

      await addStep(page, 1440);
      await page.keyboard.type('Check the fenders');
      await page.keyboard.press('Enter');
      await openPanel(page).waitFor({ state: 'detached' });

      await landed(page, added, [
        { label: 'Check the fenders', color: 'terracotta', leadsTo: [] },
        { label: 'Read the tide table', color: 'terracotta', leadsTo: [] },
        { label: 'Splice an eye into the old mooring line before the first tide', color: 'sky', leadsTo: [] },
      ]);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });

  for (const width of [820, 1440]) {
    hostTest(`${browserName}: at ${width}px a name another device gives the step before anything is typed shows in the field, and Enter keeps it`, async () => {
      const { page, errors, device } = await openHost({ browserName, width, motion: true });
      try {
        await addStep(page, width);
        await landed(page, () => window.engine.device.activeReplica.outbox.length, 0);
        const step = await page.evaluate(() => window.session.treeData().nodes.find(({ label }) => label === '').id);
        for (let turn = 0; turn < 100 && !device.engine.device.activeReplica.confirmedRows(`tree/${TREE}`).some(({ id }) => id === step); turn += 1) {
          device.engine.kickPull();
          await page.waitForTimeout(50);
        }
        await device.run(new ChangeStep(TREE, step, { label: 'Read the tide table' }));

        await pulled(page, () => document.querySelector('.st-detail-panel--open [placeholder="Name this step"]')?.value === 'Read the tide table');
        await page.keyboard.press('Enter');
        await openPanel(page).waitFor({ state: 'detached' });
        assert.deepEqual({ added: await page.evaluate(added), errors }, { added: [{ label: 'Read the tide table', color: 'terracotta', leadsTo: [] }], errors: [] });
      } finally { await page.close(); }
    });
  }
}
