import assert from 'node:assert/strict';
import { chromium, webkit } from 'playwright';
import { hostTest, linkPosition, nodePosition, openHost, startRoadmapHost } from './skillTreeViewHost.js';
import { STEP_DETAIL } from '../../../src/products/roadmap/copy.js';

startRoadmapHost({ realScene: true, browserTypes: { chromium, webkit } });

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
      await page.evaluate(() => {
        const scene = window.scene;
        const canvas = document.querySelector('canvas[data-graph-focus]');
        const at = (id) => { const node = scene.nodesById.get(id); if (!node) return null; const point = scene.projectToScreen(node.x, node.y); return [Math.round(point.x), Math.round(point.y)]; };
        const now = () => { const box = canvas.getBoundingClientRect(); return { t: Math.round(performance.now()), knots: at('knots'), charts: at('charts'), selected: [...scene.selectedIds], box: [box.left, box.top, box.width, box.height].map(Math.round), inner: [innerWidth, innerHeight] }; };
        window.story = [];
        for (const type of ['pointerdown', 'pointermove', 'pointerup', 'pointercancel', 'touchstart', 'touchend', 'click']) {
          window.addEventListener(type, (event) => window.story.push({ type, x: event.clientX, y: event.clientY, on: event.target?.className?.toString().slice(0, 60) || event.target?.tagName, ...now() }), true);
        }
        let last = '';
        const look = () => { const { t, ...rest } = now(); const said = JSON.stringify(rest); if (said !== last) { last = said; window.story.push({ type: 'frame', t, ...rest }); } requestAnimationFrame(look); };
        look();
      });
      await page.evaluate(() => window.scene.longPress('knots'));
      await page.getByRole('group', { name: '1 selected', exact: true }).waitFor();
      const aimed = await nodePosition(page, 'charts');
      await page.evaluate((aimed) => window.story.push({ type: 'aimed', ...aimed, t: Math.round(performance.now()) }), aimed);
      await canvas.tap({ position: aimed });
      try { await page.getByRole('group', { name: '2 selected', exact: true }).waitFor(); } catch (error) {
        for (const line of await page.evaluate(() => window.story)) console.log(`STORY ${JSON.stringify(line)}`);
        console.log(`STORY body ${JSON.stringify(await page.locator('body').innerText())}`);
        throw error;
      }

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
