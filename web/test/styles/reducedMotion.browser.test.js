import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { chromium, webkit } from 'playwright';

for (const engine of [chromium, webkit]) {
  test(`${engine.name()}: with Reduce Motion on, what is shown again stands at once, takes the focus in the same step and leaves nothing in transition`, async () => {
    const browser = await engine.launch({ headless: true });
    try {
      const page = await browser.newPage({ reducedMotion: 'reduce' });
      const styles = readFileSync(new URL('../../src/styles/global.css', import.meta.url), 'utf8');
      await page.setContent(`<style>${styles}</style>
        <style>.room { transition: opacity 240ms; } .room.is-covered { opacity: 0; visibility: hidden; }</style>
        <div class="room is-covered"><button>Graph</button></div>`);

      const seen = await page.evaluate(() => {
        const room = document.querySelector('.room');
        const button = room.querySelector('button');
        const covered = getComputedStyle(room).opacity;

        room.classList.remove('is-covered');
        button.focus();

        return { covered, opacity: getComputedStyle(room).opacity, focused: document.activeElement === button, transitions: document.getAnimations().length };
      });

      assert.deepEqual(seen, { covered: '0', opacity: '1', focused: true, transitions: 0 });
    } finally { await browser.close(); }
  });
}
