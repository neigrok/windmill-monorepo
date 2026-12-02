import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { withBrowserErrors } from '../browserFixture.js';
import { createBoardScrollHost } from './boardScrollHost.js';

const host = createBoardScrollHost('strained');
after(host.close);

// A slow runner: the CPU four times slower, and Inter late by 1.5 s with a wide face in its place, so every card's width and
// height shift as the Board mounts and scrolls.
async function strain(page) {
  await page.route('**/*.woff2', async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 1500));
    await route.continue();
  });
  await page.addInitScript(() => document.addEventListener('DOMContentLoaded', () => {
    const wide = document.createElement('style');
    wide.textContent = ":root { --font-text: 'Inter Variable', Verdana, sans-serif !important; }";
    document.head.append(wide);
  }));
  await (await page.context().newCDPSession(page)).send('Emulation.setCPUThrottlingRate', { rate: 4 });
}

test('Chromium 1440: a fast scroll on a strained machine lays the window out without an effect setting state frame after frame', async (t) => {
  const { page } = await host.openCap({ width: 1440, height: 900 }, 'desktop', { prepare: strain });
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Show all 4,000' }).click();
      const run = await page.evaluate(async () => {
        const scroller = window.scrollers()[0];
        let most = 0;
        for (let count = 0; count < 150; count += 1) {
          scroller.scrollTop += 600;
          await new Promise((resolve) => requestAnimationFrame(resolve));
          most = Math.max(most, document.querySelectorAll('.st-board .st-board-card').length);
        }
        await window.settle();
        return { scrolled: scroller.scrollTop > 60000, most };
      });
      t.diagnostic(`strained 1440: at most ${run.most} card nodes over 150 frames at 600 px`);
      assert.deepEqual({ scrolled: run.scrolled, bounded: run.most <= 160 }, { scrolled: true, bounded: true });
    });
  } finally {
    await page.close();
  }
});
