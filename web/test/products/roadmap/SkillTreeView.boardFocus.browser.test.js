// The Board in the room, deep in a large roadmap: focus the person did not steer lands on a card in view, and the Board
// stays where it stands.

import assert from 'node:assert/strict';
import { chromium, webkit } from 'playwright';
import { hostTest, openHost, startRoadmapHost } from './skillTreeViewHost.js';

startRoadmapHost({ browserTypes: { chromium, webkit } });

// Scrolls the Board to `top`, lets its cards settle, and names the Up next card standing nearest the middle of the view.
async function deepInUpNext(page, top) {
  return page.evaluate(async (top) => {
    const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
    const settle = async () => {
      let last = '';
      for (let still = 0, count = 0; still < 8 && count < 150; count += 1) {
        await frame();
        const now = [...document.querySelectorAll('.st-board-card')].map((card) => card.dataset.stepId + Math.round(card.getBoundingClientRect().top)).join();
        still = now === last ? still + 1 : 0;
        last = now;
      }
    };
    const scroller = document.querySelector('.st-board-columns');
    scroller.scrollTop = top;
    await settle();
    const view = scroller.getBoundingClientRect();
    const cards = [...document.querySelectorAll('[data-column="upNext"] .st-board-card')];
    const middle = (card) => (card.getBoundingClientRect().top + card.getBoundingClientRect().bottom) / 2;
    const at = cards.reduce((best, card) => (Math.abs(middle(card) - (view.top + view.bottom) / 2) < Math.abs(middle(best) - (view.top + view.bottom) / 2) ? card : best));
    return { id: at.dataset.stepId, next: cards[cards.indexOf(at) + 1].dataset.stepId, top: Math.round(at.getBoundingClientRect().top) };
  }, top);
}

// The Board's scroll, and the focused card: its step, column, top edge and whether it stands in the view below the heading.
const standing = (page) => page.evaluate(() => {
  const scroller = document.querySelector('.st-board-columns');
  const view = scroller.getBoundingClientRect();
  const card = document.activeElement;
  const box = card.getBoundingClientRect();
  return { scrollTop: Math.round(scroller.scrollTop), step: card.dataset.stepId ?? null, column: card.closest('[data-column]')?.dataset.column ?? null,
    top: Math.round(box.top), inView: box.top >= view.top + 52 && box.bottom <= view.bottom };
});

// The room moves a completed card and its focus at once; the device's copy holds the mark once its write has landed.
const marksWritten = (page, ids) => page.waitForFunction((ids) => ids.every((id) => window.session.roadmap().marks.completed.has(id)), ids);

for (const [browserName, width] of [['chromium', 1440], ['webkit', 1440], ['webkit', 1000]]) {
  hostTest(`${browserName} ${width}: C deep in Up next holds the Board and hands focus to the card that takes the completed card’s place, so a second C completes a card in view`, async () => {
    const { page, errors } = await openHost({ browserName, width, height: 900, surface: 'board', large: true, broad: true, milestone: true });
    try {
      await page.waitForFunction(() => document.querySelectorAll('[data-column="upNext"] .st-board-card').length > 15);
      const card = await deepInUpNext(page, 30000);
      await page.locator(`.st-board-card[data-step-id="${card.id}"]`).focus();
      await page.keyboard.press('c');
      await page.waitForFunction((id) => document.activeElement.dataset.stepId === id, card.next);
      const first = await standing(page);
      await page.keyboard.press('c');
      await page.waitForFunction((id) => document.activeElement.dataset.stepId !== id && document.activeElement.closest('[data-column="upNext"]'), card.next);
      const second = await standing(page);
      await marksWritten(page, [card.id, card.next]);
      assert.deepEqual({ first, second: { ...second, step: null }, completed: await page.evaluate((ids) => ids.map((id) => window.session.roadmap().marks.completed.has(id)), [card.id, card.next]) }, {
        first: { scrollTop: 30000, step: card.next, column: 'upNext', top: card.top, inView: true },
        second: { scrollTop: 30000, step: null, column: 'upNext', top: card.top, inView: true },
        completed: [true, true],
      });
      assert.deepEqual(errors, []);
    } finally {
      await page.close();
    }
  });
}

hostTest('chromium 1440: closing a step page after completing its step there lands beside where the card stood, and the Board stays put', async () => {
  const { page, errors } = await openHost({ browserName: 'chromium', width: 1440, height: 900, surface: 'board', large: true, broad: true, milestone: true });
  try {
    await page.waitForFunction(() => document.querySelectorAll('[data-column="upNext"] .st-board-card').length > 15);
    const card = await deepInUpNext(page, 30000);
    await page.locator(`.st-board-card[data-step-id="${card.id}"]`).click();
    await page.locator('.st-board-step-layer article').waitFor();
    await page.locator('.st-board-step-layer').getByRole('button', { name: 'Complete', exact: true }).click();
    await page.waitForFunction((id) => window.session.roadmap().marks.completed.has(id) && !document.querySelector(`[data-column="upNext"] .st-board-card[data-step-id="${id}"]`), card.id);
    await page.keyboard.press('Escape');
    await page.locator('.st-board-step-layer article').waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement.closest('[data-column="upNext"]'));
    const closed = await standing(page);
    await page.keyboard.press('ArrowDown');
    const arrow = await standing(page);
    assert.deepEqual({ closed, arrow: { ...arrow, step: null, top: null } }, {
      closed: { scrollTop: 30000, step: card.next, column: 'upNext', top: card.top, inView: true },
      arrow: { scrollTop: 30000, step: null, column: 'upNext', top: null, inView: true },
    });
    assert.deepEqual(errors, []);
  } finally {
    await page.close();
  }
});
