import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { withBrowserErrors } from '../browserFixture.js';
import { createBoardScrollHost } from './boardScrollHost.js';

const host = createBoardScrollHost('handoffs');
after(host.close);

// A hand-off the person did not steer lands on a stop already in view and never moves the Board.
const deepUpNext = async (page, key) => {
  await page.evaluate(async () => { window.scrollers()[0].scrollTop = 30000; await window.settle(); });
  const card = await page.evaluate(() => window.upNextAtMiddle());
  await page.locator(`.st-board-card[data-step-id="${card.id}"]`).focus();
  const before = await page.evaluate(() => window.standing());
  await page.keyboard.press(key);
  await page.waitForFunction((id) => document.activeElement.dataset.stepId === id, card.after[0]);
  await page.evaluate(() => window.settle());
  return { card, before };
};

test('Chromium 1440: C deep in Up next leaves the Board where it stands, focus on the card that takes the completed card’s place', async () => {
  const { page } = await host.openCap({ width: 1440, height: 900 }, 'desktop');
  try {
    await withBrowserErrors(page, async () => {
      const { card, before } = await deepUpNext(page, 'c');
      assert.deepEqual({ standing: await page.evaluate(() => window.standing()), done: await page.locator('[data-column="done"] .st-board-columns-heading').getAttribute('aria-label') },
        { standing: { scrollTop: before.scrollTop, step: card.after[0], column: 'upNext', top: before.top }, done: 'Done, 4,001 steps' });
    });
  } finally {
    await page.close();
  }
});

test('Chromium 1440: Delete deep in Up next hands focus to the card that takes the deleted card’s place, and ArrowDown moves only to the next', async () => {
  const { page } = await host.openCap({ width: 1440, height: 900 }, 'desktop');
  try {
    await withBrowserErrors(page, async () => {
      const { card, before } = await deepUpNext(page, 'Delete');
      const deleted = await page.evaluate(() => window.standing());
      await page.keyboard.press('ArrowDown');
      await page.evaluate(() => window.settle());
      assert.deepEqual({ deleted, arrow: await page.evaluate(() => window.standing()), count: await page.locator('[data-column="upNext"] .st-board-columns-heading').getAttribute('aria-label') }, {
        deleted: { scrollTop: before.scrollTop, step: card.after[0], column: 'upNext', top: before.top },
        arrow: { scrollTop: before.scrollTop, step: card.after[1], column: 'upNext', top: (await page.evaluate(() => window.standing())).top },
        count: 'Up next, 1,999 steps',
      });
    });
  } finally {
    await page.close();
  }
});

test('Chromium: folding the focused Done column to the tablet rail hands focus to a card in view and leaves the Board where it stands', async () => {
  const { page } = await host.openCap({ width: 1440, height: 900 }, 'desktop');
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Show all 4,000' }).click();
      await page.evaluate(async () => { window.scrollers()[0].scrollTop = 60000; await window.settle(); });
      await page.evaluate(() => {
        const view = window.scrollers()[0].getBoundingClientRect();
        [...document.querySelectorAll('[data-column="done"] .st-board-card')].find((card) => card.getBoundingClientRect().top > view.top + 200).focus();
      });
      const before = await page.evaluate(() => window.standing());
      await page.setViewportSize({ width: 1000, height: 900 });
      await page.evaluate(() => window.setBand('tablet'));
      await page.waitForFunction(() => document.activeElement.closest('[data-column]') && document.activeElement.closest('[data-column]').dataset.column !== 'done');
      await page.evaluate(() => window.settle());
      const after = await page.evaluate(() => window.standing());
      const expected = await page.evaluate(() => (window.columnInView('upNext') ? 'upNext' : 'locked'));
      assert.deepEqual({ before: before.column, scrollTop: after.scrollTop, column: after.column, inView: after.top > 52 && after.top < 900 },
        { before: 'done', scrollTop: before.scrollTop, column: expected, inView: true });
    });
  } finally {
    await page.close();
  }
});

// WebKit drops the scroll when a swap shrinks the Board, from deep inside to 3864 and from the bottom to 0.
for (const engine of ['chromium', 'webkit']) {
  test(`${engine} 1000: Show on the rail keeps the Board where it stood, or at its new end when the swap shortens it past there`, async () => {
    const { page } = await host.openCap({ width: 1000, height: 900 }, 'tablet', { engine });
    try {
      await withBrowserErrors(page, async () => {
        const show = async (name, top) => {
          await page.evaluate(async (top) => {
            const scroller = window.scrollers()[0];
            scroller.scrollTop = top ?? scroller.scrollHeight;
            await window.settle();
          }, top);
          const before = await page.evaluate(() => window.scrollers()[0].scrollTop);
          await page.getByRole('button', { name: `Show ${name}` }).click();
          await page.waitForFunction((name) => document.activeElement.textContent.includes(`Show ${name === 'Done' ? 'Locked' : 'Done'}`), name);
          await page.evaluate(() => window.settle());
          return page.evaluate((before) => {
            const scroller = window.scrollers()[0];
            return { before: Math.round(before), after: Math.round(scroller.scrollTop), end: Math.round(scroller.scrollHeight - scroller.clientHeight), rail: document.querySelector('.st-board-columns-rail').dataset.column };
          }, before);
        };
        const fromBottom = await show('Done', null);
        const back = await show('Locked', fromBottom.after);
        const deep = await show('Done', fromBottom.end - 4000);
        assert.deepEqual({ fromBottom, back, deep }, {
          fromBottom: { before: fromBottom.before, after: fromBottom.end, end: fromBottom.end, rail: 'locked' },
          back: { before: fromBottom.end, after: fromBottom.end, end: back.end, rail: 'done' },
          deep: { before: fromBottom.end - 4000, after: fromBottom.end - 4000, end: deep.end, rail: 'locked' },
        });
      });
    } finally {
      await page.close();
    }
  });
}

test('Chromium 1440: with no card in view to take it, a hand-off rests focus on the Board’s scroller, so C completes nothing out of view', async () => {
  const { page } = await host.openCap({ width: 1440, height: 900 }, 'desktop');
  try {
    await withBrowserErrors(page, async () => {
      await page.evaluate(async () => { window.scrollers()[0].scrollTop = 30000; await window.settle(); });
      const card = await page.evaluate(() => window.upNextAtMiddle());
      await page.locator(`.st-board-card[data-step-id="${card.id}"]`).focus();
      await page.evaluate((id) => {
        for (const other of document.querySelectorAll('.st-board-card')) if (other !== document.activeElement) other.disabled = true;
        window.completeStep(id);
      }, card.id);
      await page.waitForFunction(() => document.activeElement.matches('[data-board-scroller]'));
      await page.evaluate(async () => {
        for (const other of document.querySelectorAll('.st-board-card')) other.disabled = false;
        await window.settle();
      });
      await page.keyboard.press('c');
      await page.evaluate(() => window.settle());
      assert.deepEqual(await page.evaluate(() => ({ focused: document.activeElement.className, scrollTop: window.scrollers()[0].scrollTop,
        done: document.querySelector('[data-column="done"] .st-board-columns-heading').getAttribute('aria-label') })),
      { focused: 'st-board-columns', scrollTop: 30000, done: 'Done, 4,001 steps' });
    });
  } finally {
    await page.close();
  }
});

test('Chromium 1440: a completion that unlocks 4,000 steps renders only the cards near the view once their wake is over, the Board where it stood', async (t) => {
  const { page } = await host.openCap({ width: 1440, height: 900 }, 'desktop');
  try {
    await withBrowserErrors(page, async () => {
      await page.evaluate(async () => { window.scrollers()[0].scrollTop = 30000; await window.settle(); });
      await page.evaluate(() => window.completeStep('u0'));
      await page.waitForFunction(() => document.querySelector('[data-column="upNext"] .st-board-columns-heading').getAttribute('aria-label') === 'Up next, 5,999 steps');
      const during = await page.evaluate(() => document.querySelectorAll('.st-board .st-board-card').length);
      await page.waitForFunction(() => document.querySelectorAll('.st-board-card.is-arrived').length === 0, null, { timeout: 10000 });
      await page.evaluate(() => window.settle());
      const after = await page.evaluate(() => ({ nodes: window.rendered(), scrollTop: window.scrollers()[0].scrollTop }));
      t.diagnostic(`4,000 arrivals: ${during} card nodes as they landed, ${JSON.stringify(after.nodes)} once the wake was over`);
      assert.deepEqual({ bounded: Object.values(after.nodes).reduce((sum, count) => sum + count, 0) <= 120, scrollTop: after.scrollTop, locked: after.nodes.locked },
        { bounded: true, scrollTop: 30000, locked: 0 });
    });
  } finally {
    await page.close();
  }
});

test('Chromium 390: Complete swiped open on a card deep in Up next hands focus to the card that takes its place, the pane where it stood', async () => {
  const { page } = await host.openCap({ width: 390, height: 844 }, 'phone');
  try {
    await withBrowserErrors(page, async () => {
      await page.evaluate(async () => { window.scrollers()[0].scrollTop = 30000; await window.settle(); });
      const card = await page.evaluate(() => window.upNextAtMiddle());
      await page.locator(`.st-board-card[data-step-id="${card.id}"]`).focus();
      const before = await page.evaluate(() => window.standing());
      await page.keyboard.press('Tab');
      assert.equal(await page.evaluate(() => document.activeElement.matches('.st-board-swipe-complete')), true);
      await page.keyboard.press('Enter');
      await page.waitForFunction((id) => document.activeElement.dataset.stepId === id, card.after[0]);
      await page.evaluate(() => window.settle());
      assert.deepEqual(await page.evaluate(() => window.standing()), { scrollTop: before.scrollTop, step: card.after[0], column: 'upNext', top: before.top });
    });
  } finally {
    await page.close();
  }
});
