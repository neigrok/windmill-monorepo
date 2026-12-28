import assert from 'node:assert/strict';
import { chromium, webkit } from 'playwright';
import { hostTest, landed, linkPosition, nodePosition, openHost, pulled, startRoadmapHost, TREE } from './skillTreeViewHost.js';
import { ChangePrerequisites, ChangeStep, DeleteStep } from '../../../src/products/roadmap/domain/steps.js';
import { STEP_DETAIL } from '../../../src/products/roadmap/copy.js';

startRoadmapHost({ realScene: true, browserTypes: { chromium, webkit } });

// What the Graph lights, and what its bar says is selected, or null where no bar stands.
const selection = () => ({
  lit: [...window.scene.selectedIds],
  bar: document.querySelector('.st-selection-count')?.textContent ?? document.querySelector('[role="group"][aria-label$=" selected"]')?.getAttribute('aria-label') ?? null,
});
const stands = (id) => window.scene.nodesById.has(id);
const gone = (id) => !window.scene.nodesById.has(id);

// The room selects only what the roadmap holds: what another device deletes is let go of, as if by hand.
for (const browserName of ['chromium', 'webkit']) {
  hostTest(`${browserName}: a step and a link deleted elsewhere leave the desktop's selection, and the step comes back unselected`, async () => {
    const { page, errors, device } = await openHost({ browserName, width: 1440, broad: true, legend: true });
    try {
      const canvas = page.locator('canvas[data-graph-focus]');
      for (const id of ['knots', 'charts', 'dock']) await canvas.click({ position: await nodePosition(page, id), modifiers: ['Shift'] });
      await canvas.click({ position: await linkPosition(page, 'wind', 'dock'), modifiers: ['Shift'] });
      await landed(page, selection, { lit: ['knots', 'charts', 'dock'], bar: '4 selected' });

      await device.run(new ChangePrerequisites(TREE, 'dock', { remove: ['wind'] }));
      await device.run(new DeleteStep(TREE, 'charts'));
      await pulled(page, gone, 'charts');
      await landed(page, selection, { lit: ['knots', 'dock'], bar: '2 selected' });
      await page.getByRole('button', { name: 'Recolor selection to Learn', exact: true }).click();
      await landed(page, () => window.session.treeData().nodes.map(({ id, color }) => `${id} ${color}`), ['course terracotta', 'wind olive', 'dock olive', 'knots olive']);
      // A step's change that reaches the server after its delete brings the step back, so the recolour is sent first.
      await landed(page, () => window.engine.device.activeReplica.outbox.length, 0);

      await device.run(new ChangeStep(TREE, 'charts', { label: 'Read the new charts' }));
      await pulled(page, stands, 'charts');
      await landed(page, selection, { lit: ['knots', 'dock'], bar: '2 selected' });

      await device.run(new DeleteStep(TREE, 'knots'));
      await pulled(page, gone, 'knots');
      await landed(page, selection, { lit: ['dock'], bar: null });
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });

  hostTest(`${browserName}: a step deleted elsewhere leaves the steps a tablet holds, and with the last one its bar goes`, async () => {
    const { page, errors, device } = await openHost({ browserName, width: 820, height: 1180, touch: true, broad: true });
    try {
      const canvas = page.locator('canvas[data-graph-focus]');
      await nodePosition(page, 'knots');
      await page.evaluate(() => window.scene.longPress('knots'));
      await page.getByRole('group', { name: '1 selected', exact: true }).waitFor();
      await canvas.tap({ position: await nodePosition(page, 'charts') });
      await landed(page, selection, { lit: ['knots', 'charts'], bar: '2 selected' });

      await device.run(new DeleteStep(TREE, 'charts'));
      await pulled(page, gone, 'charts');
      await landed(page, selection, { lit: ['knots'], bar: '1 selected' });

      await device.run(new ChangeStep(TREE, 'charts', { label: 'Read the new charts' }));
      await pulled(page, stands, 'charts');
      await landed(page, selection, { lit: ['knots'], bar: '1 selected' });

      await device.run(new DeleteStep(TREE, 'knots'));
      await pulled(page, gone, 'knots');
      await landed(page, selection, { lit: [], bar: null });
      await canvas.tap({ position: await nodePosition(page, 'dock') });
      await page.getByRole('article', { name: 'Leave the dock', exact: true }).waitFor();
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });

  hostTest(`${browserName}: the tablet's question to remove a link goes with the link`, async () => {
    const { page, errors, device } = await openHost({ browserName, width: 820, height: 1180, touch: true });
    try {
      await nodePosition(page, 'dock');
      await page.locator('canvas[data-graph-focus]').tap({ position: await linkPosition(page, 'wind', 'dock') });
      const question = page.getByRole('group', { name: 'Remove this link', exact: true });
      await question.waitFor();

      await device.run(new ChangePrerequisites(TREE, 'dock', { remove: ['wind'] }));
      await pulled(page, () => window.scene.renderModel.edges.length === 1);
      await question.waitFor({ state: 'detached', timeout: 5000 });
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });

  hostTest(`${browserName}: a link drawn from a step deleted elsewhere is drawn on from the place it began at, and lands with its release`, async () => {
    const { page, errors, device } = await openHost({ browserName, width: 1440, broad: true });
    try {
      await page.locator('canvas[data-graph-focus]').click({ position: await nodePosition(page, 'charts'), modifiers: ['Shift'] });
      const charts = await page.evaluate(() => { const { x, y } = window.scene.nodesById.get('charts'); return { x, y }; });
      await page.locator('.st-affordances--on .st-port').first().hover();
      await page.mouse.down();
      await page.locator('.st-connect--on').waitFor();

      await device.run(new DeleteStep(TREE, 'charts'));
      await pulled(page, gone, 'charts');
      const box = await page.locator('canvas[data-graph-focus]').boundingBox();
      const dock = await nodePosition(page, 'dock');
      await page.mouse.move(box.x + dock.x, box.y + dock.y);
      await page.locator('.st-connect-ring--on').waitFor({ timeout: 5000 });
      const drawn = await page.evaluate(({ x, y }) => {
        const start = window.scene.projectToScreen(x, y);
        return { from: document.querySelector('.st-connect-ghost').getAttribute('d').split(' Q ')[0], began: `M ${start.x} ${start.y}` };
      }, charts);
      assert.equal(drawn.from, drawn.began);
      await page.mouse.up();
      await page.locator('.st-connect--on').waitFor({ state: 'detached' });

      await landed(page, () => window.engine.device.activeReplica.outbox.length, 0);
      await device.run(new ChangeStep(TREE, 'charts', { label: 'Read the new charts' }));
      await pulled(page, stands, 'charts');
      await landed(page, () => window.session.treeData().nodes.find(({ id }) => id === 'dock').prerequisites.sort(), ['charts', 'wind']);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('Chromium: every step chosen while a delete is held leaves out the step it holds', async () => {
  const { page, errors } = await openHost({ width: 1440, broad: true });
  try {
    const canvas = page.locator('canvas[data-graph-focus]');
    await canvas.click({ position: await nodePosition(page, 'charts') });
    await page.getByRole('button', { name: STEP_DETAIL.more, exact: true }).click();
    await page.getByRole('menuitem', { name: 'Delete step', exact: true }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Delete', exact: true }).click();
    await page.waitForFunction(gone, 'charts');

    await canvas.focus();
    await page.keyboard.press('ControlOrMeta+a');
    await landed(page, selection, { lit: ['course', 'wind', 'dock', 'knots'], bar: '4 selected' });
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});
