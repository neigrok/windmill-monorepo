// Roadmap Coach's proposal parts in a browser, over the real Graph scene and the real Board (boards 07.1, 07.2, 08.1 and
// 08.2): Review turns Preview on, the room draws the proposal and takes no edit, and Esc, the bar's exit or a decision
// gives the room back as it was; below the docked width the review is a bottom sheet.
import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { boardColumns, withBrowserErrors } from '../../browserFixture.js';
import { startProposalHost } from './proposalHost.js';

const starting = startProposalHost('proposal-preview-test');
after(async () => (await starting).stop());

async function withPage(query, size, run) {
  const host = await starting;
  const page = await host.open(query, size);
  try {
    await withBrowserErrors(page, () => run(page, host));
  } finally {
    await page.close();
  }
}

const calls = (page) => page.evaluate(() => window.calls.map((call) => call.join(' ')));
// What stands on the Graph: each step at its seat, the links the scene draws itself, the marks drawn over them by what
// they are, and the camera.
const graph = (page) => page.evaluate(() => {
  const scene = window.scene;
  const stroked = (stroke, dashed) => [...document.querySelectorAll('.st-proposal-marks path')].filter((path) => path.getAttribute('stroke') === stroke
    && path.hasAttribute('stroke-dasharray') === dashed).length;
  const filled = (fill) => [...document.querySelectorAll('.st-proposal-marks circle')].filter((circle) => circle.getAttribute('fill') === fill).length;
  return {
    seats: Object.fromEntries([...scene.nodesById].map(([id, node]) => [id, [Math.round(node.x), Math.round(node.y)]])),
    links: scene.renderModel.edges.map((edge) => `${edge.from}→${edge.to}`).sort(),
    marks: document.querySelector('.st-proposal-marks') === null ? null
      : { newLinks: stroked('var(--color-brand)', true), goneLinks: stroked('var(--text-tertiary)', true),
        minuses: filled('var(--text-tertiary)'), newSteps: filled('var(--color-brand-soft)'), badges: filled('var(--color-brand)') },
    faded: [...scene.nodesById.keys()].filter((id) => scene.nodeBatch.faded[scene.nodeBatch.idToIndex.get(id)] === 1),
    named: Object.fromEntries([...document.querySelectorAll('.st-label')].filter((label) => label.dataset.nodeId && label.style.color).map((label) => [label.dataset.nodeId, label.style.color])),
    view: scene.getViewpoint(),
    tool: scene.input.tool.constructor.name,
  };
});
const pressStep = async (page, id) => {
  const at = await page.evaluate((step) => {
    const node = window.scene.nodesById.get(step);
    const seat = window.scene.projectToScreen(node.x, node.y);
    const frame = window.scene.canvas.getBoundingClientRect();
    return { x: frame.left + seat.x, y: frame.top + seat.y };
  }, id);
  await page.mouse.click(at.x, at.y);
};
// The preview stands, or has gone, once the picture has settled and a frame has placed its overlays and captions.
const drawn = (page, on) => page.waitForFunction((standing) => {
  const scene = window.scene;
  return (scene.underPreview !== null) === standing && !scene.settle && !scene.overlaysDirty && !scene.labelOverlay.dirty;
}, on, { polling: 20, timeout: 30000 });
const previewOn = (page) => drawn(page, true);
const previewOff = (page) => drawn(page, false);

test('Chromium: Review draws the proposal on the Graph at the layout\'s seats; the picture takes no pick or activation; Esc gives it back exactly', async () => {
  await withPage('stage=graph', undefined, async (page) => {
    const resting = await graph(page);
    assert.deepEqual({ marks: resting.marks, tool: resting.tool, steps: Object.keys(resting.seats).length }, { marks: null, tool: 'NavigateTool', steps: 8 });
    await pressStep(page, 'wind');
    assert.deepEqual(await calls(page), ['pick wind', 'activate wind'], 'with Preview off a step opens as it does today');
    await page.evaluate(() => { window.calls.length = 0; window.scene.select(null); window.calls.length = 0; });
    const before = await graph(page);

    await page.getByRole('button', { name: 'Review', exact: true }).click();
    await previewOn(page);
    const drawn = await graph(page);
    const seated = await page.evaluate(() => Object.fromEntries(window.preview.picture.steps.map((step) => [step.id, [Math.round(step.x), Math.round(step.y)]])));
    assert.deepEqual({ seats: drawn.seats, links: drawn.links, marks: drawn.marks, faded: drawn.faded, named: drawn.named, tool: drawn.tool }, {
      seats: seated,
      links: ['bowline→solo', 'course→parts', 'dock→triangle', 'parts→bowline', 'parts→rig', 'parts→wind', 'rig→dock', 'wind→dock'],
      marks: { newLinks: 2, goneLinks: 1, minuses: 1, newSteps: 1, badges: 1 },
      faded: [],
      named: { instructor: 'var(--color-brand)' },
      tool: 'PreviewTool',
    });
    assert.equal(await page.getByRole('button', { name: 'Reviewing' }).getAttribute('aria-pressed'), 'true');
    assert.equal(await page.locator('.st-coach-review-line').textContent(), 'Previewing 3 changes');

    for (const step of ['wind', 'instructor', 'rig']) await pressStep(page, step);
    assert.deepEqual(await calls(page), ['review'], 'a press on a step under Preview picks and opens nothing');
    assert.equal(await page.evaluate(() => {
      window.scene.setLongPress((id) => window.calls.push(['hold', id]));
      return window.scene.toolContext.onLongPress('wind');
    }), false, 'a long press under Preview starts nothing');

    await page.keyboard.press('Escape');
    await previewOff(page);
    assert.deepEqual(await calls(page), ['review', 'exit']);
    assert.deepEqual(await graph(page), before);
    assert.equal(await page.evaluate(() => window.scene.renderModel === window.resting), true, 'the room\'s own model stands again');
    assert.equal(await page.locator('.st-coach-review-bar').count(), 0);
    await pressStep(page, 'wind');
    assert.deepEqual((await calls(page)).slice(2), ['pick wind', 'activate wind']);
    assert.equal(await page.evaluate(() => window.scene.toolContext.onLongPress('wind')), true);
    assert.deepEqual((await calls(page)).slice(4), ['hold wind']);

    // The card's pressed Reviewing ends the preview too.
    await page.evaluate(() => { window.scene.select(null); window.calls.length = 0; });
    await page.getByRole('button', { name: 'Review', exact: true }).click();
    await previewOn(page);
    await page.getByRole('button', { name: 'Reviewing' }).click();
    await previewOff(page);
    assert.deepEqual(await calls(page), ['review', 'exit']);
    assert.deepEqual(await graph(page), before);
  });
});

test('Chromium: what the room hands the scene under Preview is kept for its end, and the bar\'s exit ends it as Esc does', async () => {
  await withPage('stage=graph&reviewing&proposal=tidy', undefined, async (page) => {
    await previewOn(page);
    const drawn = await graph(page);
    assert.deepEqual({ marks: drawn.marks, faded: drawn.faded, named: drawn.named }, {
      marks: { newLinks: 2, goneLinks: 2, minuses: 2, newSteps: 1, badges: 1 },
      faded: ['bowline'],
      named: { bowline: 'var(--text-tertiary)', instructor: 'var(--color-brand)' },
    });

    // The room's roadmap changes under the preview: a step is renamed and another is marked done.
    await page.evaluate(() => {
      window.later = { ...window.resting, nodes: window.resting.nodes.map((node) => (node.id === 'wind' ? { ...node, label: 'Read the wind twice' } : { ...node })) };
      window.scene.applyModel(window.later);
      window.scene.applyStates(new Map([...window.scene.underPreview.states, ['wind', 'complete']]));
    });
    assert.deepEqual((await graph(page)).marks, drawn.marks, 'the preview stands while the room\'s picture changes under it');
    assert.equal(await page.evaluate(() => window.scene.nodesById.get('wind').label), 'Read the wind');

    await page.getByRole('button', { name: 'Exit preview' }).click();
    await previewOff(page);
    assert.deepEqual(await page.evaluate(() => ({
      model: window.scene.renderModel === window.later, wind: window.scene.nodesById.get('wind').label, state: window.scene.nodeStates.get('wind'),
      marks: document.querySelector('.st-proposal-marks'), faded: [...window.scene.nodeBatch.faded].some((value) => value === 1),
    })), { model: true, wind: 'Read the wind twice', state: 'complete', marks: null, faded: false });
    assert.deepEqual(await calls(page), ['exit']);
  });
});

test('Chromium: a proposal that no longer folds draws nothing on the Graph, and its bar says why with nothing to decide', async () => {
  await withPage('stage=graph&reviewing&proposal=stale&deleted&outcome=stale', undefined, async (page) => {
    await previewOn(page);
    const drawn = await graph(page);
    assert.deepEqual({ marks: drawn.marks, faded: drawn.faded, steps: Object.keys(drawn.seats).length },
      { marks: { newLinks: 0, goneLinks: 0, minuses: 0, newSteps: 0, badges: 0 }, faded: [], steps: 8 });
    assert.deepEqual(await page.locator('.st-coach-review-bar').evaluate((bar) => [bar.querySelector('p').textContent, [...bar.querySelectorAll('button')].map((button) => button.getAttribute('aria-label') ?? button.textContent)]),
      ['Reef the sail was deleted after this suggestion. Ask Coach for a new one.', ['Exit preview']]);
    assert.deepEqual(await page.locator('.st-coach-proposal').evaluate((card) => [card.querySelectorAll('button').length, card.querySelector('.st-coach-proposal-outcome').textContent]),
      [0, 'The roadmap changed since. Nothing was applied.']);

    // A full load of a roadmap ends a preview that stands.
    assert.deepEqual(await page.evaluate(() => {
      window.scene.setModel(window.resting);
      return { under: window.scene.underPreview, marks: document.querySelector('.st-proposal-marks'), tool: window.scene.input.tool.constructor.name };
    }), { under: null, marks: null, tool: 'NavigateTool' });
  });
});

const boardMarks = (page) => page.evaluate(() => Object.fromEntries([...document.querySelectorAll('.st-board-card')].map((card) => [
  card.querySelector('.st-board-card-title').textContent,
  [...card.classList].filter((name) => name.startsWith('is-proposed-')).map((name) => name.slice(12)).concat(card.querySelector('.st-board-card-proposed')?.textContent ?? []).join(' · '),
])));

test('Chromium: Review draws the proposal on the Board: a ghost card, a struck card and a dot, in their columns; no card opens or completes; Apply ends it', async () => {
  await withPage('stage=board&proposal=tidy', undefined, async (page) => {
    const resting = await boardColumns(page);
    assert.deepEqual(resting, [
      'locked: Leave the dock, Sail a triangle, Sail solo',
      'upNext: Read the wind, Tie a bowline',
      'done: Rig the boat, Name the boat parts, Choose a sailing course',
    ]);
    assert.deepEqual(Object.values(await boardMarks(page)), ['', '', '', '', '', '', '', ''], 'with Preview off no card wears a mark');

    await page.getByRole('button', { name: 'Review', exact: true }).click();
    await page.locator('.st-board-card.is-proposed-added').waitFor();
    await page.waitForFunction(() => document.querySelectorAll('.st-board-card.is-leaving').length === 0, null, { timeout: 30000 });
    assert.deepEqual(await boardColumns(page), [
      'locked: Leave the dock, Sail a triangle, Sail solo, Sail with an instructor',
      'upNext: Read the wind, Tie a bowline',
      'done: Rig the boat alone, Name the boat parts, Choose a sailing course',
    ]);
    assert.deepEqual(await boardMarks(page), {
      'Leave the dock': 'kept', 'Sail a triangle': 'kept', 'Sail solo': 'changed · Changed', 'Sail with an instructor': 'added · New step',
      'Read the wind': 'kept', 'Tie a bowline': 'removed · Remove step',
      'Rig the boat alone': 'changed · Changed', 'Name the boat parts': 'kept', 'Choose a sailing course': 'kept',
    });
    assert.deepEqual(await page.locator('.st-board-card.is-proposed-added').evaluate((card) => [getComputedStyle(card).borderTopStyle, card.getAttribute('aria-disabled')]), ['dashed', 'true']);
    assert.match(await page.locator('.st-board-card.is-proposed-removed .st-board-card-title').evaluate((title) => getComputedStyle(title).textDecorationLine), /line-through/);

    // A press where the card stands: the card says it is disabled, so only the pointer itself can try it.
    for (const step of ['wind', 'instructor']) {
      const box = await page.locator(`.st-board-card[data-step-id="${step}"]`).boundingBox();
      await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
    }
    await page.locator('.st-board-card[data-step-id="wind"]').focus();
    await page.keyboard.press('c');
    await page.keyboard.press('Enter');
    await page.keyboard.press('Delete');
    await page.keyboard.press('Backspace');
    assert.deepEqual(await calls(page), ['review'], 'no card opens, completes or deletes under Preview');

    await page.getByRole('button', { name: 'Apply' }).click();
    // The Board regroups to the roadmap as it stands: the ghost card leaves and the renamed one reads as it did.
    await page.locator('.st-board-card[data-step-id="instructor"]').waitFor({ state: 'detached', timeout: 30000 });
    await page.locator('.st-board-card.is-proposed').first().waitFor({ state: 'detached', timeout: 30000 });
    assert.deepEqual(await calls(page), ['review', 'apply']);
    assert.deepEqual(await boardColumns(page), resting);
    await page.locator('.st-board-card[data-step-id="wind"]').click();
    assert.deepEqual((await calls(page)).slice(2), ['open wind']);
  });
});

const sheet = (page) => page.locator('dialog.wm-sheet');
const PHONE = { width: 390, height: 844 };

test('Chromium: full width, Review and the card\'s head open the review sheet: the Graph and the Changes a tab apart, Reject and Apply at its foot; Esc closes it', async () => {
  await withPage('stage=page', PHONE, async (page) => {
    assert.equal(await sheet(page).count(), 0);
    await page.locator('.st-coach-proposal-head').click();
    await sheet(page).waitFor();
    assert.deepEqual(await sheet(page).evaluate((dialog) => ({
      modal: dialog.matches(':modal'), named: dialog.getAttribute('aria-label'),
      head: [dialog.querySelector('h2').textContent, dialog.querySelector('.st-coach-review-count').textContent],
      tabs: [...dialog.querySelectorAll('[role="tab"]')].map((tab) => `${tab.textContent}${tab.getAttribute('aria-selected') === 'true' ? ' ✓' : ''}`),
      graph: dialog.querySelector('[role="tabpanel"] svg[role="img"]').getAttribute('aria-label'),
      names: dialog.querySelectorAll('.st-coach-diff-name').length,
      foot: [...dialog.querySelectorAll('.st-coach-review-foot button')].map((button) => button.textContent),
      handle: getComputedStyle(dialog.querySelector('.wm-sheet-grabber')).width,
    })), {
      modal: true, named: 'Learn to sail', head: ['Learn to sail', '3 suggested changes'], tabs: ['Graph ✓', 'Changes'],
      graph: '3 suggested changes', names: 9, foot: ['Reject', 'Apply'], handle: '36px',
    });
    assert.equal(await page.locator('.st-coach-proposal .st-coach-button--soft').textContent(), 'Reviewing');

    await page.getByRole('tab', { name: 'Graph' }).press('ArrowRight');
    assert.deepEqual(await sheet(page).evaluate((dialog) => ({
      tabs: [...dialog.querySelectorAll('[role="tab"]')].map((tab) => `${tab.textContent}${tab.getAttribute('aria-selected') === 'true' ? ' ✓' : ''}`),
      focused: document.activeElement.textContent,
      sections: [...dialog.querySelectorAll('.st-coach-change')].map((section) => `${section.querySelector('.st-coach-change-title').textContent} · ${section.querySelector('.st-coach-change-subtitle').textContent}`),
    })), {
      tabs: ['Graph', 'Changes ✓'], focused: 'Changes',
      sections: ['Sail with an instructor · New step', 'Sail solo · Requires changed', 'Rig the boat · Description rewritten'],
    });

    await page.keyboard.press('Escape');
    await sheet(page).waitFor({ state: 'detached' });
    assert.deepEqual(await calls(page), ['review', 'close']);

    await page.getByRole('button', { name: 'Review', exact: true }).click();
    await sheet(page).waitFor();
    await sheet(page).getByRole('button', { name: 'Apply' }).click();
    await sheet(page).waitFor({ state: 'detached' });
    assert.deepEqual(await calls(page), ['review', 'close', 'review', 'apply']);
    assert.deepEqual(await page.locator('.st-coach-proposal').evaluate((card) => [card.querySelectorAll('.st-coach-button').length, card.querySelector('.st-coach-proposal-outcome').textContent]), [0, 'Applied']);
  });
});

test('Chromium: a swipe down from the sheet\'s head closes it, a short one lets it return, and the Close button closes it', async () => {
  await withPage('stage=page&reviewing', PHONE, async (page) => {
    await sheet(page).waitFor();
    const drag = async (by) => {
      const head = await page.locator('.st-coach-review-title').boundingBox();
      await page.mouse.move(head.x + 40, head.y + 8);
      await page.mouse.down();
      await page.mouse.move(head.x + 40, head.y + 8 + by / 2, { steps: 3 });
      await page.mouse.move(head.x + 40, head.y + 8 + by, { steps: 3 });
    };
    await drag(40);
    assert.equal(await sheet(page).evaluate((dialog) => dialog.style.transform), 'translateY(40px)');
    await page.mouse.up();
    assert.deepEqual([await sheet(page).evaluate((dialog) => dialog.style.transform), await calls(page)], ['', []]);

    await drag(160);
    await page.mouse.up();
    await sheet(page).waitFor({ state: 'detached' });
    assert.deepEqual(await calls(page), ['close']);

    await page.getByRole('button', { name: 'Review', exact: true }).click();
    await sheet(page).getByRole('button', { name: 'Close' }).click();
    await sheet(page).waitFor({ state: 'detached' });
    assert.deepEqual(await calls(page), ['close', 'review', 'close']);
  });
});
