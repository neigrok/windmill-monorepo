import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { createStepDetailHost, calls, card, events, focusedName, hash, learnToSailNodes } from './stepDetailHost.js';

const host = createStepDetailHost('actions');
after(host.close);

// The meta line as it reads, the step's one verb wherever it stands, and what holds focus.
// What the meta line shows: words for assistive technology alone are left out.
const meta = (page) => page.evaluate(() => ({
  line: [...document.querySelector('.st-step-meta').children].map((part) => {
    const shown = part.cloneNode(true);
    shown.querySelectorAll('.st-step-hidden').forEach((hidden) => hidden.remove());
    return shown.textContent;
  }).filter((text) => text !== '·').join(' · '),
  verbs: [...document.querySelectorAll('.st-step-verb')].map((verb) => verb.textContent),
  focus: document.activeElement.matches('.st-board-step-status') ? `state ${document.activeElement.textContent}`
    : document.activeElement.matches('article') ? 'article' : document.activeElement.getAttribute('aria-label') ?? document.activeElement.textContent,
}));
const toast = (page) => page.locator('.st-board-toast');

for (const engine of ['Chromium', 'WebKit']) {
  for (const viewport of [{ width: 390, height: 844 }, { width: 744, height: 960 }, { width: 1440, height: 960 }]) {
    test(`${engine} ${viewport.width}: Complete keeps focus on the state and says what opened in the toast, whose Undo gives the mark back; Reset previews what it relocks`, { timeout: 30000 }, async () => {
      await host.start();
      const errors = [];
      const page = await host.openRoom({ engine, viewport, start: '#/app/sail?step=wind' }, errors);
      page.setDefaultTimeout(10000);
      try {
        await page.evaluate(() => document.fonts.ready);
        await page.waitForFunction(() => document.activeElement?.matches('article'));
        assert.deepEqual(await meta(page), { line: 'Up next · Sky', verbs: ['Complete'], focus: 'article' });
        await page.getByRole('button', { name: 'Complete', exact: true }).focus();
        await page.keyboard.press('Enter');
        await toast(page).waitFor();
        assert.deepEqual([await meta(page), await toast(page).innerText()], [
          { line: 'Done · Sky', verbs: ['Reset'], focus: 'state Done' },
          'Leave the dock is up next\nUndo',
        ]);

        const reset = page.getByRole('button', { name: 'Reset', exact: true });
        const before = await reset.boundingBox();
        await reset.focus();
        const tooltip = page.getByRole('tooltip');
        await tooltip.waitFor();
        assert.deepEqual([await tooltip.textContent(), await reset.getAttribute('aria-describedby') === await tooltip.getAttribute('id'), await reset.boundingBox()],
          ['Reset returns 1 step to Locked', true, before]);
        const covers = await tooltip.evaluate((tip) => {
          const box = tip.getBoundingClientRect();
          const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
          return box.top >= 0 && box.bottom <= innerHeight && box.left >= 0 && box.right <= innerWidth && !hit?.closest('.st-step-verb');
        });
        assert.equal(covers, true);
        await page.getByRole('button', { name: 'Undo', exact: true }).click();
        await page.locator('.st-board-step-status--upNext').waitFor();
        await toast(page).waitFor({ state: 'detached' });
        assert.deepEqual((await meta(page)).verbs, ['Complete']);
        assert.deepEqual(await calls(page), ['complete wind', 'notify Leave the dock is up next', 'restore wind']);
        assert.deepEqual(await events(page), [
          'roadmap_board_step_open {"surface":"document","column":"upNext","door":"link"}',
          'roadmap_board_step_action {"surface":"document","action":"complete"}',
          'roadmap_board_step_action {"surface":"document","action":"undo"}',
        ]);
        assert.deepEqual(errors, []);
      } finally { await page.context().close(); }
    });
  }
}

test('Chromium: Reset says what it relocked in the toast, and its Undo marks the step done again at the Undo’s time, so it heads Done', async () => {
  await host.start();
  const errors = [];
  const page = await host.openRoom({ viewport: { width: 1440, height: 960 } }, errors);
  const column = (name) => page.evaluate((name) => [...document.querySelectorAll(`[data-column="${name}"] .st-board-card-title`)].map((title) => title.textContent), name);
  const waitForColumn = (name, titles) => page.waitForFunction(({ name, titles }) => JSON.stringify([...document.querySelectorAll(`[data-column="${name}"] .st-board-card-title`)].map((node) => node.textContent)) === JSON.stringify(titles), { name, titles });
  try {
    assert.deepEqual(await column('done'), ['Rig the boat', 'Name the boat parts', 'Choose a sailing course']);
    await card(page, 'Name the boat parts').click();
    await page.getByRole('button', { name: 'Reset', exact: true }).hover();
    assert.equal(await page.getByRole('tooltip').textContent(), 'Reset returns 2 steps to Locked');
    await page.getByRole('button', { name: 'Reset', exact: true }).click();
    await waitForColumn('done', ['Rig the boat', 'Choose a sailing course']);
    assert.equal(await toast(page).innerText(), '2 steps locked again\nUndo');
    await page.getByRole('button', { name: 'Undo', exact: true }).click();
    await waitForColumn('done', ['Name the boat parts', 'Rig the boat', 'Choose a sailing course']);
    assert.deepEqual([(await meta(page)).line, await calls(page)], ['Done · Sky', ['reset parts', 'notify 2 steps locked again', 'restore parts']]);
    assert.equal(await page.locator('.st-board-card.is-arrived').count(), 0);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

test('Chromium: an Undo that throws reports its static operation, and no event claims it worked', async () => {
  await host.start();
  const errors = [];
  const page = await host.openRoom({ viewport: { width: 1440, height: 960 }, start: '#/app/sail?step=wind' }, errors);
  try {
    await page.getByRole('button', { name: 'Complete', exact: true }).click();
    await toast(page).waitFor();
    await page.evaluate(() => { window.restoreFails = true; window.events = []; });
    await page.getByRole('button', { name: 'Undo', exact: true }).click();
    await toast(page).waitFor({ state: 'detached' });
    assert.deepEqual(await page.evaluate(() => [window.reports, window.events]), [['roadmap-step-restore'], []]);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

test('Chromium: the Undo lasts six seconds; the step stays Done with Reset after it leaves', async () => {
  await host.start();
  const errors = [];
  const time = new Date('2026-11-02T12:00:00Z');
  const page = await host.openRoom({ viewport: { width: 1440, height: 960 }, clock: time.getTime() - 60000, start: '#/app/sail?step=wind' }, errors);
  try {
    // The clock moves only as the test runs it, so the six seconds are the toast's alone.
    await page.clock.pauseAt(time);
    await page.getByRole('button', { name: 'Complete', exact: true }).click();
    await page.clock.runFor(200);
    await toast(page).waitFor();
    await page.clock.runFor(5700);
    assert.equal(await toast(page).count(), 1);
    await page.clock.runFor(600);
    await toast(page).waitFor({ state: 'detached' });
    assert.deepEqual(await meta(page), { line: 'Done · Sky', verbs: ['Reset'], focus: 'state Done' });
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

test('Chromium: with every subtask checked the meta line says so, and Complete is the one the subtasks offer', async () => {
  await host.start();
  const errors = [];
  const workspaces = { wind: { subtasks: [{ id: 's1', label: 'Watch the telltales', done: true }, { id: 's2', label: 'Try a small turn', done: false }], note: '', links: [] } };
  const page = await host.openRoom({ viewport: { width: 1440, height: 960 }, workspaces, start: '#/app/sail?step=wind' }, errors);
  try {
    assert.deepEqual([(await meta(page)).line, await page.locator('.st-step-count').evaluate((count) => [count.querySelector('.st-step-hidden').textContent,
      [...count.children].filter((part) => part.getAttribute('aria-hidden') !== 'true').length])], ['Up next · Sky · 1 to go', ['1 subtask to go', 1]]);
    await page.getByText('Try a small turn').click();
    await page.locator('.st-step-count', { hasText: 'All subtasks done' }).waitFor();
    assert.deepEqual([(await meta(page)).line, await calls(page)], ['Up next · Sky · All subtasks done', []]);
    await page.getByRole('button', { name: 'Complete', exact: true }).click();
    await page.locator('.st-board-step-status--done').waitFor();
    assert.deepEqual([await calls(page), (await events(page)).at(-1)],
      [['complete wind', 'notify Leave the dock is up next'], 'roadmap_board_step_action {"surface":"document","action":"completeFromSubtasks"}']);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

test('Chromium: a locked step has no verb; its "to go" opens Requires below, where each unmet need opens its step and Back returns', async () => {
  await host.start();
  const errors = [];
  const page = await host.openRoom({ viewport: { width: 1440, height: 960 }, start: '#/app/sail?step=dock' }, errors);
  try {
    await page.getByRole('article', { name: 'Leave the dock' }).waitFor();
    await page.waitForFunction(() => document.activeElement?.matches('article'));
    const toGo = page.getByRole('button', { name: '1 step to go', exact: true });
    assert.deepEqual([await meta(page), await toGo.getAttribute('aria-expanded')], [{ line: 'Locked · Terracotta · 1 to go', verbs: [], focus: 'article' }, 'false']);
    await toGo.click();
    const requires = page.getByRole('region', { name: 'Requires' });
    await requires.waitFor();
    assert.deepEqual([
      await toGo.getAttribute('aria-expanded'),
      await toGo.getAttribute('aria-controls') === await requires.getAttribute('id'),
      await page.getByRole('button', { name: /^Requires/ }).getAttribute('aria-expanded'),
      await requires.locator('.st-step-relation-row').allInnerTexts(),
      await requires.locator('.st-step-relation-row.is-need').allInnerTexts(),
    ], ['true', true, 'true', ['Rig the boat\nDone', 'Read the wind\nUp next'], ['Read the wind\nUp next']]);
    await requires.getByRole('link', { name: 'Read the wind, up next' }).click();
    await page.getByRole('article', { name: 'Read the wind' }).waitFor();
    assert.equal(await page.locator('.st-step-back').getAttribute('aria-label'), 'Back to Leave the dock');
    await page.locator('.st-step-back').click();
    await page.getByRole('article', { name: 'Leave the dock' }).waitFor();
    assert.deepEqual([await hash(page), await events(page)], ['#/app/sail?step=dock', [
      'roadmap_board_step_open {"surface":"document","column":"locked","door":"link"}',
      'roadmap_board_step_action {"surface":"document","action":"relation","relation":"requires","door":"count"}',
      'roadmap_board_step_open {"surface":"document","column":"upNext","door":"step"}',
    ]]);
    assert.deepEqual(errors, []);
  } finally { await page.context().close(); }
});

for (const viewport of [{ width: 1440, height: 960 }, { width: 390, height: 844 }]) {
  test(`Chromium ${viewport.width}: a step that opens a tree says how far it is in the meta line; Open tree is its verb while it goes somewhere, and never Complete or Reset`, async () => {
    await host.start();
    const errors = [];
    const page = await host.openRoom({
      viewport,
      nodes: learnToSailNodes.map((node) => ({ wind: { ...node, opens: 't_wind' }, rig: { ...node, opens: 't_rig' }, bowline: { ...node, opens: 't_gone' }, dock: { ...node, opens: 'sail' } }[node.id] ?? node)),
      opens: {
        dock: { treeId: 'sail', title: 'Learn to sail', state: 'open', done: 3, total: 8, loop: true },
        wind: { treeId: 't_wind', title: 'Wind drills', state: 'open', done: 3, total: 8, loop: false },
        rig: { treeId: 't_rig', title: 'Rig the boat', state: 'complete', done: 4, total: 4, loop: false },
        bowline: { treeId: 't_gone', missing: true },
      },
      workspaces: { wind: { subtasks: [{ id: 's1', label: 'Watch the flag', done: true }], note: '', links: [] } },
      start: '#/app/sail?step=wind',
    }, errors);
    const open = async (id, title) => {
      await page.evaluate((id) => { location.hash = `#/app/sail?step=${id}`; }, id);
      await page.getByRole('article', { name: title, exact: true }).waitFor();
      const { line, verbs } = await meta(page);
      return { line, verbs, ink: await page.locator('.st-step-verb--ink').count() };
    };
    try {
      assert.deepEqual(await open('wind', 'Read the wind'), { line: 'Up next · Sky · 3 of 8 done', verbs: ['Open tree'], ink: 1 });
      await page.getByRole('button', { name: 'Open tree', exact: true }).click();
      assert.deepEqual(await open('rig', 'Rig the boat'), { line: 'Done · Terracotta · 4 of 4 done', verbs: ['Open tree'], ink: 0 });
      assert.deepEqual(await open('bowline', 'Tie a bowline'), { line: 'Up next · Olive · Nothing at the other end', verbs: [], ink: 0 });
      assert.deepEqual(await open('dock', 'Leave the dock'), { line: 'Locked · Terracotta · 1 to go', verbs: [], ink: 0 });
      assert.deepEqual(await calls(page), ['tree wind step']);
      assert.deepEqual(errors, []);
    } finally { await page.context().close(); }
  });
}

test('Chromium: a step that owns a subtree gives its owner and a reader Open subtree beside how far it is', async () => {
  await host.start();
  const owned = { rig: { id: 't_rig', done: 1, total: 2, state: 'open' }, wind: { id: 't_wind', done: 0, total: 0, state: 'open' } };
  const nodes = learnToSailNodes.map((node) => (owned[node.id] ? { ...node, opens: 't_old', subtree: owned[node.id] } : node));
  for (const editable of [true, false]) {
    const errors = [];
    const page = await host.openRoom({ viewport: { width: 1440, height: 960 }, nodes, editable, start: '#/app/sail?step=wind' }, errors);
    try {
      await page.getByRole('article', { name: 'Read the wind' }).waitFor();
      await page.waitForFunction(() => document.activeElement?.matches('article'));
      assert.deepEqual(await meta(page), { line: 'Up next · Sky · No steps yet', verbs: ['Open subtree'], focus: 'article' });
      await page.getByRole('button', { name: 'Open subtree', exact: true }).click();
      await page.evaluate(() => { location.hash = '#/app/sail?step=rig'; });
      await page.getByRole('article', { name: 'Rig the boat' }).waitFor();
      assert.deepEqual((await meta(page)).line, 'Up next · Terracotta · 1 of 2 done');
      if (editable) {
        await page.getByRole('button', { name: 'More', exact: true }).click();
        assert.deepEqual(await page.getByRole('menuitem').allTextContents(), ['Copy link', 'Delete step']);
      }
      assert.deepEqual(await calls(page), ['tree wind step']);
      assert.deepEqual(errors, []);
    } finally { await page.context().close(); }
  }
});

for (const viewport of [{ width: 1440, height: 960 }, { width: 390, height: 844 }]) {
  test(`Chromium ${viewport.width}: where the room has Coach, Ask Coach ends the relation line and a phone's reach band carries its ✦; ⋯ holds no Ask Coach, and where it has none there is no slot at all`, async () => {
    await host.start();
    for (const coach of [true, false]) {
      const errors = [];
      const page = await host.openRoom({ viewport, coach, start: '#/app/sail?step=wind' }, errors);
      try {
        await page.getByRole('article', { name: 'Read the wind' }).waitFor();
        const doors = await page.evaluate(() => [
          document.querySelector('.st-step-relation-line .st-step-ask-coach')?.textContent ?? null,
          document.querySelector('.st-step-reach-band .st-step-band-coach')?.getAttribute('aria-label') ?? null,
          document.querySelectorAll('.st-step-coach, .st-step-phone-coach').length,
        ]);
        assert.deepEqual(doors, coach
          ? ['Ask Coach', viewport.width < 744 ? 'Ask Coach about this step' : null, 0]
          : [null, null, 0]);
        await page.getByRole('button', { name: 'More', exact: true }).click();
        assert.equal((await page.getByRole('menuitem').allTextContents()).includes('Ask Coach'), false);
        await page.keyboard.press('Escape');
        if (coach) {
          await page.locator('.st-step-ask-coach').click();
          if (viewport.width < 744) await page.getByRole('button', { name: 'Ask Coach about this step' }).click();
          assert.deepEqual([await calls(page), (await events(page)).slice(1)], viewport.width < 744
            ? [['coach wind', 'coach wind'], [
              'roadmap_board_step_action {"surface":"document","action":"askCoach","door":"line"}',
              'roadmap_board_step_action {"surface":"document","action":"askCoach","door":"band"}',
            ]]
            : [['coach wind'], ['roadmap_board_step_action {"surface":"document","action":"askCoach","door":"line"}']]);
        }
        assert.equal(await focusedName(page) !== null, true);
        assert.deepEqual(errors, []);
      } finally { await page.context().close(); }
    }
  });
}
