import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { withBrowserErrors } from '../browserFixture.js';
import { createBoardScrollHost, holdsStill, scrollTo } from './boardScrollHost.js';

const host = createBoardScrollHost('sizes');
after(host.close);

const scrollerOf = (page) => page.evaluate(() => window.scrollers().map((element) => `${element.classList[0]}${element.classList.contains('is-shown') ? ' is-shown' : ''}`));
const sum = (counts) => Object.values(counts).reduce((total, count) => total + count, 0);

for (const { width, height, breakpoint } of [
  { width: 1440, height: 900, breakpoint: 'desktop' },
  { width: 1000, height: 900, breakpoint: 'tablet' },
]) {
  test(`Chromium ${width}: a 10,000-step Board scrolls as one, every column virtualized`, async (t) => {
    const { page, firstPaint } = await host.openCap({ width, height }, breakpoint);
    try {
      await withBrowserErrors(page, async () => {
        if (breakpoint === 'tablet') await page.getByRole('button', { name: 'Show Done' }).click();
        await page.getByRole('button', { name: 'Show all 4,000' }).click();
        await page.evaluate(() => window.settle());

        assert.deepEqual(await scrollerOf(page), ['st-board-columns']);
        const counts = { top: await scrollTo(page, 'top'), middle: await scrollTo(page, 'middle'), bottom: await scrollTo(page, 'bottom') };
        t.diagnostic(`${width}: card nodes at top ${sum(counts.top)} ${JSON.stringify(counts.top)}, middle ${sum(counts.middle)} ${JSON.stringify(counts.middle)}, bottom ${sum(counts.bottom)} ${JSON.stringify(counts.bottom)}`);
        for (const where of ['top', 'middle', 'bottom']) assert.ok(sum(counts[where]) <= 190, `${where}: ${JSON.stringify(counts[where])}`);

        await scrollTo(page, 'middle');
        const standing = await page.evaluate(() => {
          const scroller = window.scrollers()[0];
          const view = scroller.getBoundingClientRect();
          return {
            headings: [...scroller.querySelectorAll('.st-board-columns-column .st-board-columns-heading')]
              .map((heading) => `${heading.closest('[data-column]').dataset.column} ${Math.round(heading.getBoundingClientRect().top - view.top)}`),
            divided: [...scroller.querySelectorAll('.st-board-columns-column .st-board-columns-heading')].every((heading) => heading.classList.contains('is-scrolled')),
            rail: [...scroller.querySelectorAll('.st-board-columns-rail .st-board-columns-show')].map((show) => {
              const box = show.getBoundingClientRect();
              return `${show.closest('[data-column]').dataset.column} Show ${box.top >= view.top && box.bottom <= view.bottom ? 'in view' : 'out of view'}`;
            }),
            frames: [...scroller.querySelectorAll('[data-column]')].map((column) => Math.round(column.getBoundingClientRect().height)),
          };
        });
        assert.deepEqual(standing.headings, breakpoint === 'tablet' ? ['upNext 0', 'done 0'] : ['locked 0', 'upNext 0', 'done 0']);
        assert.equal(standing.divided, true);
        assert.deepEqual(standing.rail, breakpoint === 'tablet' ? ['locked Show in view'] : []);
        assert.equal(new Set(standing.frames).size, 1, `column frames ${standing.frames}`);

        const run = await page.evaluate(() => window.scrollThrough(600));
        t.diagnostic(`${width}: first paint ${firstPaint} ms; top to bottom ${run.frames} frames at 600 px, median ${run.median} ms, p95 ${run.p95} ms, ${run.longTasks} long tasks, at most ${run.most} card nodes`);
        assert.ok(run.most <= 190, `${run.most} card nodes at once`);
      });
    } finally {
      await page.close();
    }
  });
}

test('Chromium 390: the shown column is the one scroll, virtualized the same way under a dock that stays put', async (t) => {
  const { page, firstPaint } = await host.openCap({ width: 390, height: 844 }, 'phone');
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('tab', { name: 'Done, 4,000 steps' }).click();
      await page.getByRole('button', { name: 'Show all 4,000' }).click();
      await page.evaluate(() => window.settle());

      assert.deepEqual(await scrollerOf(page), ['st-board-phone-pane is-shown']);
      await scrollTo(page, 'top');
      const atRest = await page.evaluate(() => window.firstCards());
      const dock = () => page.locator('.st-board-phone-band').evaluate((band) => Math.round(band.getBoundingClientRect().top));
      const docked = await dock();

      const counts = { top: await scrollTo(page, 'top'), middle: await scrollTo(page, 'middle'), bottom: await scrollTo(page, 'bottom') };
      t.diagnostic(`390: card nodes at top ${sum(counts.top)} ${JSON.stringify(counts.top)}, middle ${sum(counts.middle)} ${JSON.stringify(counts.middle)}, bottom ${sum(counts.bottom)} ${JSON.stringify(counts.bottom)}`);
      for (const where of ['top', 'middle', 'bottom']) assert.ok(sum(counts[where]) <= 110, `${where}: ${JSON.stringify(counts[where])}`);
      assert.equal(await dock(), docked);

      const watches = await holdsStill(page);
      t.diagnostic(`390: stillness ${JSON.stringify(watches)}`);
      assert.deepEqual(watches.map(({ worst, scrolled }) => ({ worst: worst <= 1, scrolled })), watches.map(() => ({ worst: true, scrolled: 0 })));
      assert.ok(watches.slice(1).some(({ changes }) => changes > 0), 'stepping up rendered cards above the view');
      await page.evaluate(() => window.climb());
      assert.deepEqual(await page.evaluate(() => window.firstCards()), atRest);

      await page.locator('.st-board-phone-pane.is-shown .st-board-card').first().focus();
      await page.keyboard.press('End');
      await page.waitForFunction(() => document.activeElement.dataset.stepId === 'd0');
      await page.evaluate(() => window.settle());
      assert.deepEqual(await page.evaluate(() => window.focusedStanding()), { step: 'd0', clearOfHeading: true, clearOfBottom: true });

      await page.getByRole('tab', { name: 'Up next, 2,000 steps' }).click();
      assert.deepEqual(await scrollerOf(page), ['st-board-phone-pane is-shown']);

      const run = await page.evaluate(() => window.scrollThrough(600));
      t.diagnostic(`390: first paint ${firstPaint} ms; Up next top to bottom ${run.frames} frames at 600 px, median ${run.median} ms, p95 ${run.p95} ms, ${run.longTasks} long tasks, at most ${run.most} card nodes`);
      assert.ok(run.most <= 110, `${run.most} card nodes at once`);
      assert.equal(await dock(), docked);
    });
  } finally {
    await page.close();
  }
});

// A fast notch of the wheel moves the view farther in one frame than a window laid out a card at a time would reach; every
// column still shows cards in every frame of it.
test('Chromium 1440: fast wheel notches land among cards already drawn in every column', async () => {
  const { page } = await host.openCap({ width: 1440, height: 900 }, 'desktop');
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Show all 4,000' }).click();
      await page.evaluate(() => window.settle());
      await page.mouse.move(720, 500);
      await page.evaluate(() => {
        const scroller = window.scrollers()[0];
        window.blank = { locked: 0, upNext: 0, done: 0 };
        window.watching = true;
        const watch = () => {
          if (!window.watching) return;
          const view = scroller.getBoundingClientRect();
          for (const column of scroller.querySelectorAll('[data-column]')) {
            const shows = [...column.querySelectorAll('.st-board-card')].some((card) => card.getBoundingClientRect().bottom > view.top + 50 && card.getBoundingClientRect().top < view.bottom);
            if (!shows) window.blank[column.dataset.column] += 1;
          }
          requestAnimationFrame(watch);
        };
        requestAnimationFrame(watch);
      });
      for (let notch = 0; notch < 6; notch += 1) await page.mouse.wheel(0, 1500);
      await page.evaluate(() => window.settle());
      const scrolled = await page.evaluate(() => Math.round(window.scrollers()[0].scrollTop));
      assert.deepEqual({ scrolled, blank: await page.evaluate(() => { window.watching = false; return window.blank; }) },
        { scrolled: 9000, blank: { locked: 0, upNext: 0, done: 0 } });
    });
  } finally {
    await page.close();
  }
});

// A scroll that carries the view farther in one frame than the window reaches, as two notches of the wheel do landing
// before one frame on a busy machine: the window is laid out for it before that frame paints, so the frame shows cards in
// every column.
for (const engine of ['chromium', 'webkit']) {
  test(`${engine} 1440: a scroll past the window's reach shows cards in every column in the frame it lands`, async () => {
    const { page } = await host.openCap({ width: 1440, height: 900 }, 'desktop', { engine });
    try {
      await withBrowserErrors(page, async () => {
        await page.getByRole('button', { name: 'Show all 4,000' }).click();
        await page.evaluate(() => window.settle());
        const landings = await page.evaluate(async () => {
          const scroller = window.scrollers()[0];
          const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
          const seen = [];
          for (let leap = 0; leap < 3; leap += 1) {
            await frame();
            scroller.scrollTop += 3000;
            await frame();
            seen.push({ scrolled: Math.round(scroller.scrollTop), shown: ['locked', 'upNext', 'done'].filter((column) => window.columnInView(column)) });
            await window.settle();
          }
          return seen;
        });
        assert.deepEqual(landings, [3000, 6000, 9000].map((scrolled) => ({ scrolled, shown: ['locked', 'upNext', 'done'] })));
      });
    } finally {
      await page.close();
    }
  });
}
