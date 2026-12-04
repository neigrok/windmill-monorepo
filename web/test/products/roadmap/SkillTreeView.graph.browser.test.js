import assert from 'node:assert/strict';
import { headControl, hostTest, landed, openHost, origin, startRoadmapHost } from './skillTreeViewHost.js';
import { LINK_COPIED, STEP_DETAIL } from '../../../src/products/roadmap/copy.js';

startRoadmapHost();

hostTest('Chromium: Focus ⌄ lists the up-next steps and a pick only selects and reveals; Enter opens its document with inline Undo', async () => {
  const { page, errors } = await openHost();
  try {
    await page.getByRole('button', { name: 'Up next steps', exact: true }).click();
    const menu = page.getByRole('menu', { name: 'Up next steps' });
    assert.deepEqual(await menu.getByRole('menuitem').allTextContents(), ['Read the windUnlocks Leave the dock']);
    await menu.getByRole('menuitem', { name: /Read the wind/ }).click();
    assert.deepEqual(await page.evaluate(() => [window.revealed.at(-1), document.activeElement?.getAttribute('aria-label')]), ['wind', 'Up next steps']);
    assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_whats_next')), [
      { name: 'roadmap_whats_next', props: { step: 'open', count: '1', band: 'desktop' } },
      { name: 'roadmap_whats_next', props: { step: 'pick', count: '1', band: 'desktop' } },
    ]);
    assert.equal(await page.locator('article').count(), 0);
    await page.locator('canvas[data-graph-focus]').focus();
    await page.keyboard.press('Enter');
    await page.getByRole('article', { name: 'Read the wind' }).waitFor();
    await page.getByRole('button', { name: 'Complete', exact: true }).click();
    await landed(page, () => window.session.roadmap().marks.completed.has('wind'), true);
    await page.getByRole('button', { name: 'Undo', exact: true }).click();
    await landed(page, () => window.session.roadmap().marks.completed.has('wind'), false);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: Graph create reveals the step and Undo removes only that create', async () => {
  const { page, errors } = await openHost({ shell: true });
  try {
    const create = headControl(page, 'New step');
    await create.click();
    await page.getByRole('textbox', { name: 'Name', exact: true }).fill('Practice knots');
    await page.getByRole('button', { name: 'Create step', exact: true }).click();
    await page.locator('.st-graph-toast').waitFor();
    assert.equal(await page.locator('.st-roadmap-progress').getAttribute('aria-label'), '1 of 4 steps done');
    const created = await page.evaluate(() => window.session.treeData().nodes.find(({ label }) => label === 'Practice knots').id);
    await page.waitForFunction((id) => window.revealFrames.at(-1)?.id === id, created);
    assert.deepEqual(await page.evaluate(() => {
      const frame = window.revealFrames.at(-1);
      return { id: frame.id, installed: frame.installed, right: frame.insets.right };
    }), { id: created, installed: true, right: 24 });
    const previousReveals = await page.evaluate(() => window.revealed.length);
    await page.locator('.st-board-toast-message').click();
    await page.waitForFunction((previous) => window.revealed.length > previous, previousReveals);
    assert.equal(await page.evaluate(() => window.revealed.at(-1)), created);
    await page.locator('.st-board-toast-undo').click();
    await page.waitForFunction(() => document.querySelector('.st-roadmap-progress')?.getAttribute('aria-label') === '1 of 3 steps done');
    assert.deepEqual(await page.evaluate(() => window.session.treeData().nodes.map(({ id }) => id).sort()), ['course', 'dock', 'wind']);
    await page.waitForFunction(() => document.activeElement?.textContent === 'New step');
    assert.equal(await create.evaluate((element) => document.activeElement === element), true);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: completion in the shared document stays quiet and reader Share/Fork reach their doors', async () => {
  const owner = await openHost({ milestone: true });
  try {
    await owner.page.evaluate(() => window.scene.activate('dock'));
    await owner.page.getByRole('button', { name: 'Complete', exact: true }).click();
    await landed(owner.page, () => window.session.roadmap().marks.completed.has('dock'), true);
    assert.deepEqual(await owner.page.evaluate(() => window.ceremonies), []);
    assert.deepEqual(owner.errors, []);
  } finally { await owner.page.close(); }
  const reader = await openHost({ role: 'reader', shell: true });
  try {
    await headControl(reader.page, 'Share roadmap').click();
    await reader.page.locator('.st-graph-toast').waitFor();
    assert.equal(await reader.page.locator('.st-board-toast-message').textContent(), 'Link copied');
    assert.deepEqual(await reader.page.evaluate(() => window.copied), [`${origin}/t/t_5a11000000000001`]);
    await headControl(reader.page, 'Fork').click();
    await reader.page.getByRole('heading', { name: 'Make it yours' }).waitFor();
    await reader.page.keyboard.press('Escape');
    await reader.page.waitForFunction(() => document.activeElement?.textContent === 'Fork');
    assert.deepEqual(reader.errors, []);
  } finally { await reader.page.close(); }
});

for (const width of [744, 1440]) {
  hostTest(`Chromium: the Graph camera keeps its full canvas after selection at ${width}px`, async () => {
    const { page, errors } = await openHost({ width });
    try {
      await page.evaluate(() => window.scene.select('wind'));
      await page.evaluate(() => new Promise(requestAnimationFrame));
      assert.equal(await page.locator('article, .st-detail-panel--open').count(), 0);
      const camera = await page.locator('.st-graph-camera').evaluate((element) => ({
        right: Number.parseFloat(element.style.right), bottom: Number.parseFloat(element.style.bottom),
        height: element.getBoundingClientRect().height,
      }));
      const insets = await page.evaluate(() => window.cameraInsets);
      assert.deepEqual(camera, { right: Math.max(24, insets.right), bottom: Math.max(24, insets.bottom), height: 42 });
      assert.deepEqual(insets.blocks, [{ right: camera.right, bottom: camera.bottom, width: 245, height: 42 }], 'the legend and the minimap are off');
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

for (const width of [744, 1024, 1280, 1440]) {
  for (const ceremony of [true]) {
    hostTest(`Chromium: Graph ${ceremony ? 'ceremony' : 'completion'} toast keeps its drawn width and clears panel, minimap and camera at ${width}px`, async () => {
      const { page, errors } = await openHost({ width, height: 900, legend: true, overlays: ['legend', 'minimap'] });
      try {
        await page.evaluate(() => document.fonts.ready);
        const time = new Date('2026-11-03T12:00:00Z');
        await page.clock.install({ time: new Date(time.getTime() - 60000) });
        await page.clock.pauseAt(time);
        await page.evaluate(() => window.scene.select('wind'));
        assert.equal(await page.locator('.st-detail-panel--open').count(), 0);
        await page.clock.runFor(300);
        if (ceremony) {
          await page.evaluate(() => window.scene.options.onCeremonyToast('Read the wind done · Leave the dock up next'));
        } else {
          await page.getByRole('button', { name: width < 1024 ? 'Mark done' : 'Complete', exact: true }).click();
          await page.locator('.st-graph-toast').waitFor();
        }
        await page.clock.runFor(300);
        const selector = '.st-graph-toast .st-board-toast';
        await page.locator(selector).waitFor();
        await page.waitForFunction((selector) => {
          const toast = document.querySelector(selector).getBoundingClientRect();
          return [...document.querySelectorAll('.st-graph-camera, .st-minimap, .st-legend-dock, .st-detail-panel--open')]
            .filter((element) => element.getClientRects().length > 0)
            .every((element) => {
              const obstacle = element.getBoundingClientRect();
              return toast.right <= obstacle.left || toast.left >= obstacle.right || toast.bottom <= obstacle.top || toast.top >= obstacle.bottom;
            });
        }, selector);
        const geometry = await page.locator(selector).evaluate((element) => {
          const box = element.getBoundingClientRect();
          const message = element.querySelector('.st-board-toast-message');
          const range = document.createRange();
          range.selectNodeContents(message);
          return { inCanvas: box.left >= 0 && box.right <= innerWidth && box.top >= 0 && box.bottom <= innerHeight,
            lines: range.getClientRects().length, message: message.textContent };
        });
        assert.equal(geometry.inCanvas, true);
        assert.equal(geometry.lines, 1);
        assert.equal(geometry.message, 'Read the wind done · Leave the dock up next');
        assert.deepEqual(errors, []);
      } finally { await page.close(); }
    });
  }
}

hostTest('Chromium: tablet read-only Graph legend names its non-interactive swatches by kind', async () => {
  const { page, errors } = await openHost({ width: 744, role: 'reader', legend: true, overlays: ['legend'] });
  try {
    const legend = page.locator('.st-legend-dock');
    await legend.waitFor();
    assert.deepEqual(await legend.locator('[role="img"]').evaluateAll((elements) => elements.map((element) => ({
      tag: element.tagName, name: element.getAttribute('aria-label'), tabIndex: element.tabIndex,
    }))), [{ tag: 'SPAN', name: 'Build', tabIndex: -1 }, { tag: 'SPAN', name: 'Learn', tabIndex: -1 }]);
    assert.equal(await legend.locator('button:not([aria-label])').count(), 0);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: phone Graph toast stands above the camera at the thumb after selecting a step for both roles', async () => {
  for (const role of ['reader', 'owner']) {
    const { page, errors } = await openHost({ width: 390, role });
    try {
      await page.evaluate(() => window.scene.select('wind'));
      assert.equal(await page.locator('[data-graph-step-bar]').count(), 0);
      await page.evaluate(() => window.scene.options.onCeremonyToast('A roadmap update'));
      await page.locator('.st-graph-toast .st-board-toast').waitFor();
      await page.waitForFunction(() => {
        const toast = document.querySelector('.st-graph-toast .st-board-toast').getBoundingClientRect();
        const camera = document.querySelector('.st-graph-camera--phone').getBoundingClientRect();
        return toast.bottom <= camera.top && toast.top >= 0;
      });
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  }
});

hostTest('Chromium: the demo coach leaves Escape to the document above it', async () => {
  const { page, errors } = await openHost({ width: 390, role: 'reader', demo: true });
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    const step = page.getByRole('article', { name: 'Read the wind', exact: true });
    await step.waitFor();
    await page.keyboard.press('Escape');
    await step.waitFor({ state: 'detached' });
    assert.equal(await page.locator('[data-graph-step-bar]').count(), 0);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: a room toast over the phone step page stands above its reach band', async () => {
  const { page, errors } = await openHost({ width: 390, surface: 'board' });
  try {
    await page.locator('.st-board-phone-pane.is-shown .st-board-card[data-step-id="wind"]').click();
    await page.locator('.st-board-step-layer article').waitFor();
    await page.locator('.st-board-step-layer').getByRole('button', { name: STEP_DETAIL.more, exact: true }).click();
    await page.getByRole('menuitem', { name: STEP_DETAIL.copyLink, exact: true }).click();
    const toast = page.locator('.st-graph-toast .st-board-toast');
    await toast.waitFor();
    assert.equal(await toast.locator('.st-board-toast-message').textContent(), LINK_COPIED);
    assert.deepEqual(await page.evaluate(() => {
      const box = document.querySelector('.st-graph-toast .st-board-toast').getBoundingClientRect();
      return [...document.querySelectorAll('.st-step-reach-band')].map((band) => box.bottom <= band.getBoundingClientRect().top);
    }), [true]);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: Graph legend and selection labels use the shared Recolor copy', async () => {
  const { RECOLOR } = await import('../../../src/products/roadmap/copy.js');
  const { page, errors } = await openHost({ width: 1440, legend: true, broad: true, overlays: ['legend'] });
  try {
    const legend = page.locator('.st-legend-dock');
    await legend.waitFor();
    assert.deepEqual(await legend.locator('button[aria-label]').evaluateAll((buttons) => buttons.map((button) => button.getAttribute('aria-label'))),
      ['Build', 'Learn', 'Sky'].map(RECOLOR.kind));
    await page.evaluate(() => window.scene.options.onSelectionToggle('knots'));
    assert.equal(await page.locator('.st-detail-panel--open').count(), 0);
    await page.evaluate(() => window.scene.options.onSelectionToggle('dock'));
    const selection = page.locator('.st-selection-bar');
    await selection.waitFor();
    assert.equal(await selection.getByRole('group').getAttribute('aria-label'), RECOLOR.steps);
    assert.deepEqual(await selection.locator('.st-step-swatch').evaluateAll((buttons) => buttons.map((button) => button.getAttribute('aria-label'))),
      ['Build', 'Learn', 'Gold', 'Brick', 'Sky', 'Plum'].map(RECOLOR.selection));
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: the legend and the minimap start off; L, M and Display turn them on, the legend\'s Hide legend turns it off, and the choice stays with the roadmap', async () => {
  const { page, errors } = await openHost({ width: 1440, legend: true });
  try {
    const shown = () => page.evaluate(() => ({
      legend: document.querySelectorAll('.st-legend-dock').length, minimap: document.querySelectorAll('.st-minimap').length,
      blocks: window.cameraInsets.blocks.length,
    }));
    assert.deepEqual(await shown(), { legend: 0, minimap: 0, blocks: 1 });
    await page.locator('canvas[data-graph-focus]').focus();
    await page.keyboard.press('l');
    await page.keyboard.press('m');
    await page.locator('.st-legend-dock').waitFor();
    await page.waitForFunction(() => window.cameraInsets.blocks.length === 3);
    assert.deepEqual([await shown(), await page.locator('.st-legend-dock').evaluate((dock) => dock.classList.contains('st-legend-dock--over-minimap'))],
      [{ legend: 1, minimap: 1, blocks: 3 }, true]);
    await page.locator('.st-legend-dock > div').hover();
    await page.getByRole('button', { name: 'Hide legend', exact: true }).click();
    await page.locator('.st-legend-dock').waitFor({ state: 'detached' });
    await page.getByRole('button', { name: 'Display', exact: true }).click();
    await page.getByRole('menuitemcheckbox', { name: 'Minimap' }).click();
    await page.keyboard.press('Escape');
    await page.locator('.st-minimap').waitFor({ state: 'detached' });
    assert.deepEqual(await page.evaluate(() => [localStorage.getItem('windmill:view:legend'), localStorage.getItem('windmill:view:minimap')]),
      ['{"t_5a11000000000001":false}', '{"t_5a11000000000001":false}']);
    assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_graph_display').map(({ props }) => props)), [
      { step: 'legend', shown: true, door: 'key' },
      { step: 'minimap', shown: true, door: 'key' },
      { step: 'legend', shown: false, door: 'card' },
      { step: 'open', band: 'desktop' },
      { step: 'minimap', shown: false, door: 'menu' },
    ]);
    await page.getByRole('radio', { name: 'Board', exact: true }).click();
    await page.keyboard.press('l');
    assert.deepEqual(await shown(), { legend: 0, minimap: 0, blocks: 0 }, 'the Board takes no overlay key');
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: Manage kinds in a new step\'s kind picker turns the legend on, as its picker door, and the roadmap keeps it on', async () => {
  const { page, errors } = await openHost({ width: 1440, legend: true });
  try {
    assert.equal(await page.locator('.st-legend-dock').count(), 0);
    await page.evaluate(() => window.scene.options.onCreateChild('dock'));
    await page.getByRole('button', { name: 'Manage kinds', exact: true }).click();
    await page.locator('.st-legend-dock').waitFor();
    assert.deepEqual([
      await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_graph_display').map(({ props }) => props)),
      await page.evaluate(() => localStorage.getItem('windmill:view:legend')),
    ], [[{ step: 'legend', shown: true, door: 'picker' }], '{"t_5a11000000000001":true}']);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: a roadmap that kept the legend and the minimap on opens with both, and Display highlights a kind as the legend does', async () => {
  const { page, errors } = await openHost({ width: 1440, legend: true, overlays: ['legend', 'minimap'] });
  try {
    await page.locator('.st-legend-dock').waitFor();
    await page.locator('.st-minimap').waitFor();
    await page.getByRole('button', { name: 'Display', exact: true }).click();
    const menu = page.getByRole('menu', { name: 'Display' });
    assert.deepEqual(await menu.locator('[role^="menuitem"]').evaluateAll((rows) => rows.map((row) => `${row.textContent}${row.getAttribute('aria-checked') === 'true' ? ' ✓' : ''}`)),
      ['All ✓', 'Build', 'Learn', 'LegendL ✓', 'MinimapM ✓']);
    await menu.getByRole('menuitemradio', { name: 'Learn' }).click();
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('.st-legend-dock [style*="brand-soft"]').textContent(), 'Learn');
    await page.locator('canvas[data-graph-focus]').focus();
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Display', exact: true }).click();
    assert.equal(await menu.getByRole('menuitemradio', { name: 'All' }).getAttribute('aria-checked'), 'true');
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

for (const width of [1440, 390]) {
  hostTest(`Chromium: a reader at ${width}px has Focus ⌄ and its up-next steps, and from 744px Display on the Graph and the Board`, async () => {
    const { page, errors } = await openHost({ width, role: 'reader', legend: true });
    try {
      await page.getByRole('button', { name: 'Up next steps', exact: true }).click();
      const list = width < 744 ? page.getByRole('dialog', { name: '1 up next' }) : page.getByRole('menu', { name: 'Up next steps' });
      assert.deepEqual(await list.getByRole('menuitem').allTextContents(), ['Read the windUnlocks Leave the dock']);
      await page.keyboard.press('Escape');
      if (width >= 744) {
        await page.getByRole('button', { name: 'Display', exact: true }).click();
        assert.deepEqual(await page.getByRole('menu', { name: 'Display' }).locator('.st-room-menu-heading').allTextContents(), ['Highlight', 'Show']);
        await page.keyboard.press('Escape');
        await page.getByRole('radio', { name: 'Board', exact: true }).click();
        await page.getByRole('button', { name: 'Display', exact: true }).click();
        assert.deepEqual(await page.getByRole('menu', { name: 'Display' }).locator('.st-room-menu-heading').allTextContents(), ['Sort', 'Filter by kind']);
      } else {
        await page.getByRole('radio', { name: 'Board', exact: true }).click();
        await page.getByRole('button', { name: 'Display', exact: true }).click();
        assert.deepEqual(await page.getByRole('dialog', { name: 'Display' }).locator('.st-room-menu-heading').allTextContents(), ['Sort', 'Filter by kind']);
      }
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('Chromium: a room that opens on the Graph hands the scene its picture before anything paints, and one that opens on the Board once the Board has painted, for the Graph to show', async () => {
  const graph = await openHost();
  try {
    assert.deepEqual(await graph.page.evaluate(() => window.pictures), [{ steps: 3, boardPainted: false }]);
    assert.deepEqual(graph.errors, []);
  } finally { await graph.page.close(); }
  const { page, errors } = await openHost({ surface: 'board' });
  try {
    await page.waitForFunction(() => window.pictures?.length === 1);
    assert.deepEqual(await page.evaluate(() => window.pictures), [{ steps: 3, boardPainted: true }]);
    await page.getByRole('radio', { name: 'Graph', exact: true }).click();
    await page.locator('.st-roadmap-identity[data-view="tree"]').waitFor();
    assert.deepEqual(await page.evaluate(() => ({ pictures: window.pictures.length, steps: [...window.scene.nodesById.keys()].sort() })),
      { pictures: 1, steps: ['course', 'dock', 'wind'] });
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

// The place the room keeps for the Graph: its roadmap, the step it had open and the layout it was laid out with.
const keptPlace = (page) => page.evaluate(() => {
  const place = JSON.parse(localStorage.getItem('windmill:last-place') ?? 'null');
  return place && { treeId: place.treeId, selectedId: place.selectedId, layout: place.layout };
});

hostTest('Chromium: while the Graph\'s picture is held, a step opened on the Board, by a card or by its link, is the step the drawn picture selects and the place keeps', async () => {
  const opened = await openHost({ surface: 'board', holdIdle: true });
  try {
    await opened.page.locator('.st-board-card[data-step-id="wind"]').click();
    await opened.page.getByRole('article', { name: 'Read the wind' }).waitFor();
    assert.equal(await keptPlace(opened.page), null, 'no place is kept before the Graph has a picture');
    assert.equal(await opened.page.evaluate(() => window.flushIdle()), 1);
    await opened.page.waitForFunction(() => window.pictures?.length === 1);
    assert.deepEqual({ place: await keptPlace(opened.page), scene: await opened.page.evaluate(() => window.sceneSelection) },
      { place: { treeId: 't_5a11000000000001', selectedId: 'wind', layout: 'bubble' }, scene: 'wind' });
    assert.deepEqual(opened.errors, []);
  } finally { await opened.page.close(); }
  const linked = await openHost({ surface: 'board', holdIdle: true, step: 'wind' });
  try {
    await linked.page.getByRole('article', { name: 'Read the wind' }).waitFor();
    await linked.page.evaluate(() => window.flushIdle());
    await linked.page.waitForFunction(() => window.pictures?.length === 1);
    assert.deepEqual(await keptPlace(linked.page), { treeId: 't_5a11000000000001', selectedId: 'wind', layout: 'bubble' });
    assert.deepEqual(linked.errors, []);
  } finally { await linked.page.close(); }
});

hostTest('Chromium: a Coach preview drawn while the Graph\'s picture is held still stands over the picture once it is drawn', async () => {
  const { page, errors } = await openHost({ surface: 'board', holdIdle: true });
  try {
    await page.evaluate(() => window.scene.showPreview({ marks: new Map([['wind', 'changed']]), links: [], model: { nodes: [], edges: [] } }));
    await page.evaluate(() => window.flushIdle());
    await page.waitForFunction(() => window.pictures?.length === 1);
    assert.deepEqual(await page.evaluate(() => ({ previews: window.previews, standing: [...(window.scene.preview?.marks ?? [])] })), {
      previews: [{ marks: [['wind', 'changed']], links: [] }, { marks: [['wind', 'changed']], links: [] }], standing: [['wind', 'changed']],
    });
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: a held picture that cannot be drawn stops the room as a failed load does, reported as roadmap-load', async () => {
  const { page } = await openHost({ surface: 'board', holdIdle: true, pictureFailure: true });
  try {
    await page.evaluate(() => window.flushIdle());
    await page.getByRole('button', { name: 'Try again', exact: true }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.issues.map(({ operation, stack }) => `${operation} ${stack}`)), ['roadmap-load true']);
  } finally { await page.close(); }
});

hostTest('Chromium: a room left before its held picture was drawn draws it as it goes, so the place it keeps is an opening\'s', async () => {
  const { page, errors } = await openHost({ surface: 'board', holdIdle: true });
  try {
    await page.evaluate(() => window.fixtureUnmount());
    assert.deepEqual({ pictures: await page.evaluate(() => window.pictures), place: await keptPlace(page) },
      { pictures: [{ steps: 3, boardPainted: true }], place: { treeId: 't_5a11000000000001', selectedId: null, layout: 'bubble' } });
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});
