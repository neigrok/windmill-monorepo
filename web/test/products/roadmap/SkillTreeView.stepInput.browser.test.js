import assert from 'node:assert/strict';
import { chromium, webkit } from 'playwright';
import { hostTest, landed, openHost, pulled, startRoadmapHost, TREE } from './skillTreeViewHost.js';
import { ChangePrerequisites, ChangeStep, DeleteStep } from '../../../src/products/roadmap/domain/steps.js';
import { STEP_DETAIL } from '../../../src/products/roadmap/copy.js';

startRoadmapHost({ realScene: true, browserTypes: { chromium, webkit } });

async function nodePosition(page, id) {
  await page.waitForFunction((id) => {
    const scene = window.scene;
    const node = scene?.nodesById.get(id);
    if (!node) return false;
    const point = scene.projectToScreen(node.x, node.y);
    return scene.pick(point.x, point.y, 'mouse') === id;
  }, id);
  return page.evaluate((id) => {
    const node = window.scene.nodesById.get(id);
    return window.scene.projectToScreen(node.x, node.y);
  }, id);
}

const linkPosition = (page, from, to) => page.evaluate(([from, to]) => {
  const scene = window.scene;
  const start = scene.nodesById.get(from);
  const end = scene.nodesById.get(to);
  const point = scene.projectToScreen((start.x + end.x) / 2, (start.y + end.y) / 2);
  const link = scene.pickEdge(point.x, point.y);
  return link?.from === from && link?.to === to ? point : null;
}, [from, to]);

const dimmed = (page) => page.evaluate(() => {
  const { idToIndex, faded } = window.scene.nodeBatch;
  return [...idToIndex.keys()].filter((id) => faded[idToIndex.get(id)] === 1);
});

for (const width of [390, 744, 1440]) {
  hostTest(`Chromium: actual canvas tap at ${width}px opens the shared step and restores its canvas`, async () => {
    const { page, errors } = await openHost({ width, touch: width < 1000 });
    try {
      const canvas = page.locator('canvas[data-graph-focus]');
      const point = await nodePosition(page, 'wind');
      if (width < 1000) await canvas.tap({ position: point });
      else await canvas.click({ position: point });
      const step = page.locator('.st-board-step-layer article');
      await step.waitFor();
      assert.equal(await page.getByRole('article', { name: 'Read the wind', exact: true }).count(), 1);
      assert.equal(await page.evaluate(() => location.hash), '#/app/t_5a11000000000001?step=wind');
      assert.equal(await step.getAttribute('aria-modal'), null);
      await page.getByRole('button', { name: STEP_DETAIL.close, exact: true }).click();
      await step.waitFor({ state: 'detached' });
      await page.waitForFunction(() => document.activeElement?.matches('canvas[data-graph-focus]'));
      await page.keyboard.press('Enter');
      await step.waitFor();
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('Chromium: actual tablet edge tap followed by one node tap exits removal and opens the document', async () => {
  const { page, errors } = await openHost({ width: 744, touch: true });
  try {
    await nodePosition(page, 'wind');
    const canvas = page.locator('canvas[data-graph-focus]');
    await canvas.tap({ position: await linkPosition(page, 'wind', 'dock') });
    await page.getByRole('group', { name: 'Remove this link', exact: true }).waitFor();
    await canvas.tap({ position: await nodePosition(page, 'wind') });
    await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.session.treeData().nodes.find(({ id }) => id === 'dock').prerequisites), ['wind']);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: actual canvas Shift selection does not activate; Delete and Undo retain the Graph', async () => {
  const { page, errors } = await openHost({ width: 1440 });
  try {
    const canvas = page.locator('canvas[data-graph-focus]');
    await canvas.click({ position: await nodePosition(page, 'dock'), modifiers: ['Shift'] });
    await page.waitForFunction(() => window.scene.selectedIds.has('dock'));
    assert.equal(await page.getByRole('article').count(), 0);
    await canvas.focus();
    await page.keyboard.press('Delete');
    await page.waitForFunction(() => !window.scene.nodesById.has('dock'));
    await page.locator('.st-graph-toast .st-board-toast-undo').click();
    await page.waitForFunction(() => window.scene.nodesById.has('dock'));
    assert.equal(await page.getByRole('article').count(), 0);
    assert.equal(await page.evaluate(() => location.hash.includes('step=')), false);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

for (const [browserName, input] of [['chromium', 'touch'], ['chromium', 'keyboard'], ['webkit', 'touch'], ['webkit', 'keyboard']]) {
  hostTest(`${browserName}: an immediate ${input} action after a real tablet node tap follows the chosen relationship once`, async () => {
    const { page, errors } = await openHost({ browserName, width: 744, touch: true });
    try {
      await page.locator('canvas[data-graph-focus]').tap({ position: await nodePosition(page, 'wind') });
      const step = page.getByRole('article', { name: 'Read the wind', exact: true });
      assert.equal(await step.count(), 1);
      await step.getByRole('button', { name: /^Opens/ }).click();
      const relationship = step.getByRole('link', { name: /^Leave the dock,/ });
      if (input === 'touch') await relationship.tap();
      else await relationship.press('Enter');
      await page.getByRole('article', { name: 'Leave the dock', exact: true }).waitFor();
      assert.equal(await page.evaluate(() => location.hash), '#/app/t_5a11000000000001?step=dock');
      await page.getByRole('button', { name: 'Back to Read the wind', exact: true }).click();
      await step.waitFor();
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

for (const { room, options, holds } of [
  { room: "the owner's tablet takes taps and holds", options: { width: 820, height: 1180 }, holds: { readOnly: true, tap: true, hold: true } },
  { room: "someone else's roadmap on a desktop takes no edit", options: { width: 1440, role: 'reader', appUrl: true }, holds: { readOnly: true, tap: false, hold: false } },
]) {
  hostTest(`Chromium on a slow machine: ${room} from the moment the roadmap's name is shown`, async () => {
    const { page, errors } = await openHost(options);
    try {
      await (await page.context().newCDPSession(page)).send('Emulation.setCPUThrottlingRate', { rate: 6 });
      await page.addInitScript(() => {
        new MutationObserver((_changes, observer) => {
          if (!document.querySelector('.st-roadmap-identity')?.textContent.includes('Learn to sail')) return;
          observer.disconnect();
          const { readOnly, editTap, longPress } = window.scene;
          window.held = { readOnly, tap: Boolean(editTap), hold: Boolean(longPress) };
        }).observe(document, { childList: true, subtree: true, characterData: true });
      });
      await page.reload();
      await page.waitForFunction(() => window.held);
      assert.deepEqual(await page.evaluate(() => window.held), holds);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

// The canvas takes its new size with the frame after the window's: a step asked for sooner is where it was.
async function turn(page, size) {
  await page.setViewportSize(size);
  await page.waitForFunction(({ width }) => window.innerWidth === width && window.scene.camera.viewportWidth === window.scene.canvas.clientWidth, size);
}

// A tablet on its side is a desktop's window and upright it is a tablet's: turned, the Graph takes the other editor whole.
for (const browserName of ['chromium', 'webkit']) {
  hostTest(`${browserName}: a tablet turned on its side ends Connect and edits its Graph by the pointer`, async () => {
    const { page, errors } = await openHost({ browserName, width: 820, height: 1180, touch: true });
    try {
      const canvas = page.locator('canvas[data-graph-focus]');
      await canvas.tap({ position: await nodePosition(page, 'wind') });
      await page.getByRole('button', { name: 'More', exact: true }).click();
      await page.getByRole('menuitem', { name: 'Connect', exact: true }).click();
      await page.getByRole('group', { name: 'Choose a step to connect', exact: true }).waitFor();
      assert.deepEqual(await dimmed(page), ['course', 'dock']);

      await turn(page, { width: 1180, height: 820 });
      await page.locator('.st-affordances--on').waitFor();
      assert.deepEqual(await dimmed(page), []);
      await canvas.click({ position: await nodePosition(page, 'dock') });
      await page.getByRole('article', { name: 'Leave the dock', exact: true }).waitFor();
      await page.keyboard.press('Escape');

      await page.locator('.st-affordances--on .st-plus').click();
      await page.waitForFunction(() => window.scene.nodesById.size === 4);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });

  hostTest(`${browserName}: a tablet turned upright edits its Graph by the panel's tools`, async () => {
    const { page, errors } = await openHost({ browserName, width: 1180, height: 820, touch: true });
    try {
      await nodePosition(page, 'dock');
      await turn(page, { width: 820, height: 1180 });

      const canvas = page.locator('canvas[data-graph-focus]');
      const course = await nodePosition(page, 'course');
      await canvas.tap({ position: course });
      await page.getByRole('button', { name: 'More', exact: true }).click();
      await page.getByRole('menuitem', { name: 'Connect', exact: true }).click();
      await page.getByRole('group', { name: 'Choose a step to connect', exact: true }).waitFor();

      const dock = await nodePosition(page, 'dock');
      await canvas.tap({ position: dock });
      await page.waitForFunction(() => window.scene.renderModel.edges.some((edge) => edge.from === 'course' && edge.to === 'dock'));
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });

  hostTest(`${browserName}: a tablet turned in the middle of dragging a link leaves no step dimmed`, async () => {
    const { page, errors } = await openHost({ browserName, width: 1180, height: 820 });
    try {
      await page.locator('canvas[data-graph-focus]').click({ position: await nodePosition(page, 'wind') });
      await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
      await page.keyboard.press('Escape');
      await page.locator('.st-affordances--on .st-port').first().hover();
      await page.mouse.down();
      assert.deepEqual(await dimmed(page), ['course']);

      await turn(page, { width: 820, height: 1180 });
      assert.deepEqual(await dimmed(page), []);
      await page.mouse.up();
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });

  hostTest(`${browserName}: several steps selected pass from one editor to the other as a tablet is turned`, async () => {
    const { page, errors } = await openHost({ browserName, width: 1180, height: 820, touch: true, broad: true });
    try {
      const canvas = page.locator('canvas[data-graph-focus]');
      await canvas.click({ position: await nodePosition(page, 'knots'), modifiers: ['Shift'] });
      await canvas.click({ position: await nodePosition(page, 'charts'), modifiers: ['Shift'] });

      await turn(page, { width: 820, height: 1180 });
      await page.getByRole('group', { name: '2 selected', exact: true }).waitFor();
      await canvas.tap({ position: await nodePosition(page, 'dock') });
      await page.getByRole('group', { name: '3 selected', exact: true }).waitFor();

      await turn(page, { width: 1180, height: 820 });
      assert.deepEqual(await page.evaluate(() => [...window.scene.selectedIds]), ['knots', 'charts', 'dock']);
      await canvas.click({ position: await nodePosition(page, 'wind') });
      await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });

  hostTest(`${browserName}: a link selected on a tablet's side is not deleted with the steps its bar counts upright`, async () => {
    const { page, errors } = await openHost({ browserName, width: 820, height: 1180, touch: true, broad: true });
    try {
      const canvas = page.locator('canvas[data-graph-focus]');
      await nodePosition(page, 'knots');
      await page.evaluate(() => window.scene.longPress('knots'));
      await page.getByRole('group', { name: '1 selected', exact: true }).waitFor();
      await canvas.tap({ position: await nodePosition(page, 'charts') });
      await page.getByRole('group', { name: '2 selected', exact: true }).waitFor();

      await turn(page, { width: 1180, height: 820 });
      await canvas.click({ position: await linkPosition(page, 'wind', 'dock'), modifiers: ['Shift'] });
      await page.waitForFunction(() => window.scene.selectedEdges.size === 1);

      await turn(page, { width: 820, height: 1180 });
      await page.getByRole('button', { name: 'Delete 2 steps', exact: true }).click();
      await page.waitForFunction(() => window.scene.nodesById.size === 3);
      assert.deepEqual(await page.evaluate(() => window.session.treeData().nodes.map(({ id, prerequisites }) => `${id}<${prerequisites}`)), ['course<', 'wind<course', 'dock<wind']);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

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
