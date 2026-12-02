import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { withBrowserErrors } from '../browserFixture.js';
import { createBoardScrollHost, holdsStill, scrollTo } from './boardScrollHost.js';

const host = createBoardScrollHost('stillness');
after(host.close);

for (const { width, height, breakpoint } of [
  { width: 1440, height: 900, breakpoint: 'desktop' },
  { width: 1000, height: 900, breakpoint: 'tablet' },
]) {
  test(`Chromium ${width}: nothing in view moves as a 10,000-step Board's cards settle, and a climb brings every column back to its place`, async (t) => {
    const { page } = await host.openCap({ width, height }, breakpoint);
    try {
      await withBrowserErrors(page, async () => {
        if (breakpoint === 'tablet') await page.getByRole('button', { name: 'Show Done' }).click();
        await page.getByRole('button', { name: 'Show all 4,000' }).click();
        await page.evaluate(() => window.settle());
        await scrollTo(page, 'top');
        const atRest = await page.evaluate(() => window.firstCards());

        const watches = await holdsStill(page);
        t.diagnostic(`${width}: stillness ${JSON.stringify(watches)}`);
        assert.deepEqual(watches.map(({ worst, scrolled }) => ({ worst: worst <= 1, scrolled })), watches.map(() => ({ worst: true, scrolled: 0 })));
        assert.ok(watches.slice(1).some(({ changes }) => changes > 0), 'stepping up rendered cards above the view');
        if (breakpoint === 'desktop') {
          await page.evaluate(() => {
            const view = window.scrollers()[0].getBoundingClientRect();
            [...document.querySelectorAll('[data-column="locked"] .st-board-card')].find((card) => card.getBoundingClientRect().top > view.top + 100).focus();
          });
          await page.keyboard.press('End');
          await page.waitForFunction(() => document.activeElement.dataset.stepId === 'l3999');
          await page.evaluate(() => window.settle());
          assert.deepEqual(await page.evaluate(() => window.focusedStanding()), { step: 'l3999', clearOfHeading: true, clearOfBottom: true });
        }
        await page.evaluate(() => window.climb());
        assert.deepEqual(await page.evaluate(() => window.firstCards()), atRest);

        await holdsStill(page);
        await page.evaluate(() => window.find('399'));
        await page.evaluate(() => window.settle());
        await page.evaluate(() => window.climb());
        assert.deepEqual({ rendered: await page.evaluate(() => window.rendered()), first: await page.evaluate(() => window.firstCards()) },
          { rendered: breakpoint === 'tablet' ? { locked: 0, upNext: 2, done: 14 } : { locked: 14, upNext: 2, done: 14 }, first: atRest });
        await page.evaluate(() => window.find(''));
        await page.evaluate(() => window.settle());

        await page.locator('[data-column="done"] .st-board-card').first().focus();
        await page.keyboard.press('End');
        await page.waitForFunction(() => document.activeElement.dataset.stepId === 'd0');
        await page.evaluate(() => window.settle());
        assert.deepEqual(await page.evaluate(() => window.focusedStanding()), { step: 'd0', clearOfHeading: true, clearOfBottom: true });
        await page.keyboard.press('Home');
        await page.waitForFunction(() => document.activeElement.dataset.stepId === 'd3999');
        await page.evaluate(() => window.settle());
        assert.deepEqual(await page.evaluate(() => window.focusedStanding()), { step: 'd3999', clearOfHeading: true, clearOfBottom: true });
      });
    } finally {
      await page.close();
    }
  });
}

// WebKit renders a settle before it announces the wheel's scroll; the run still takes it up. What is left is the run easing
// back into place as the view rises, a few px a notch.
for (const engine of ['chromium', 'webkit']) {
  test(`${engine} 1440: a slow wheel up from deep among unmeasured cards moves no card in view beyond the scroll but for the ease-back`, async (t) => {
    const { page } = await host.openCap({ width: 1440, height: 900 }, 'desktop', { engine });
    try {
      await withBrowserErrors(page, async () => {
        await page.getByRole('button', { name: 'Show all 4,000' }).click();
        const box = await page.evaluate(async () => {
          const scroller = window.scrollers()[0];
          scroller.scrollTop = (scroller.scrollHeight - scroller.clientHeight) / 2;
          await window.settle();
          const view = scroller.getBoundingClientRect();
          return [view.left + view.width / 2, view.top + view.height / 2];
        });
        await page.mouse.move(box[0], box[1]);
        await page.evaluate(() => window.watchSlip());
        for (let notch = 0; notch < 30; notch += 1) {
          await page.mouse.wheel(0, -350);
          await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(resolve)));
        }
        await page.evaluate(() => window.settle());
        const slip = await page.evaluate(() => window.stopSlip());
        t.diagnostic(`${engine} 1440 slow wheel up: worst slip ${slip.worst} px, ${slip.over20} frames over 20 px`);
        assert.deepEqual({ over20: slip.over20, easeBackOnly: slip.worst <= 10 }, { over20: 0, easeBackOnly: true });
      });
    } finally {
      await page.close();
    }
  });
}

// Narrowing or widening the Board re-estimates every card above the view at the new width, which can carry a column's window
// far past what is in view; the first card clear of the sticky heading, which the column holds still, renders throughout and
// stands where it stood, there and back.
test('Chromium: narrowing a 1440 Board to a tablet\'s and widening it back holds Up next\'s first card in view where it stood', async () => {
  const { page } = await host.openCap({ width: 1440, height: 900 }, 'desktop');
  try {
    await withBrowserErrors(page, async () => {
      const standing = (step = null) => page.evaluate((step) => {
        const scroller = window.scrollers()[0];
        const view = scroller.getBoundingClientRect();
        const clear = view.top + parseFloat(getComputedStyle(scroller).scrollPaddingTop);
        const cards = [...document.querySelectorAll('[data-column="upNext"] .st-board-card')];
        const card = step === null ? cards.find((each) => each.getBoundingClientRect().bottom > clear) : cards.find((each) => each.dataset.stepId === step);
        return { scrollTop: Math.round(scroller.scrollTop), step: card?.dataset.stepId ?? step, top: card && Math.round(card.getBoundingClientRect().top - view.top) };
      }, step);
      const resize = async (width, band) => {
        await page.setViewportSize({ width, height: 900 });
        await page.evaluate((band) => window.setBand(band), band);
        await page.evaluate(() => window.settle());
      };
      await page.evaluate(async () => { window.scrollers()[0].scrollTop = 60000; await window.settle(); });
      const before = await standing();
      await resize(1000, 'tablet');
      const narrowed = await standing(before.step);
      const tablet = await standing();
      await resize(1440, 'desktop');
      assert.deepEqual({ narrowed, widened: await standing(tablet.step) }, { narrowed: before, widened: tablet });
    });
  } finally {
    await page.close();
  }
});

// A kind filter turned on and off deep in the Board changes which cards each column holds; no column is left standing off
// by what it held before, so a climb straight after finds cards in every column, frame after frame.
test('Chromium 1440: a kind filter turned on and off deep leaves every column on the scroll, and a climb finds cards in each', async () => {
  const { page } = await host.openCap({ width: 1440, height: 900 }, 'desktop');
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Show all 4,000' }).click();
      await page.evaluate(async () => {
        const scroller = window.scrollers()[0];
        scroller.scrollTop = (scroller.scrollHeight - scroller.clientHeight) / 2;
        await window.settle();
        window.kind('sky');
        await window.settle();
        window.kind('sky');
        await window.settle();
      });
      const standingOff = await page.evaluate(() => Math.max(...[...document.querySelectorAll('.st-board-cards')].map((run) => Math.abs(parseFloat(run.style.marginTop) || 0))));
      await page.mouse.move(250, 500);
      await page.evaluate(() => {
        const scroller = window.scrollers()[0];
        window.blank = { locked: 0, upNext: 0, done: 0 };
        window.climbing = true;
        const watch = () => {
          if (!window.climbing) return;
          const view = scroller.getBoundingClientRect();
          for (const column of scroller.querySelectorAll('[data-column]')) {
            const run = column.querySelector('.st-board-cards').getBoundingClientRect();
            const spans = run.top < view.top + 60 && run.bottom > view.bottom - 60;
            const shows = [...column.querySelectorAll('.st-board-card')].some((card) => card.getBoundingClientRect().bottom > view.top + 50 && card.getBoundingClientRect().top < view.bottom);
            if (spans && !shows) window.blank[column.dataset.column] += 1;
          }
          requestAnimationFrame(watch);
        };
        requestAnimationFrame(watch);
      });
      for (let notch = 0; notch < 15; notch += 1) {
        await page.mouse.wheel(0, -400);
        await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(resolve)));
      }
      await page.evaluate(() => window.settle());
      const blank = await page.evaluate(() => { window.climbing = false; return window.blank; });
      assert.deepEqual({ standingOff: standingOff < 900, blank }, { standingOff: true, blank: { locked: 0, upNext: 0, done: 0 } });
    });
  } finally {
    await page.close();
  }
});
