import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { createStepDetailHost, calls, card } from './stepDetailHost.js';

const host = createStepDetailHost('copy-geometry');
const { start, openRoom } = host;
after(host.close);

// Where the recovery card stands: under the bar's corner, inside the window, every control reachable, and the toast's
// Undo still free below it.
const geometry = (recovery) => recovery.evaluate((node) => {
  const box = node.getBoundingClientRect();
  const bar = document.querySelector('.st-step-bar').getBoundingClientRect();
  const corner = document.querySelector('.st-step-corner').getBoundingClientRect();
  const least = innerWidth < 744 ? 44 : 32;
  return {
    underCorner: box.top >= bar.bottom && (innerWidth < 744
      ? Math.round(box.left) === 16 && Math.round(innerWidth - box.right) === 16
      : Math.round(box.right) === Math.round(corner.right)),
    inside: box.left >= 0 && box.right <= innerWidth && box.bottom <= innerHeight,
    modal: !!node.closest('[aria-modal="true"]'),
    controls: [...node.querySelectorAll('button, input')].map((control) => {
      const bounds = control.getBoundingClientRect();
      return bounds.height >= least && control.contains(document.elementFromPoint(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2));
    }),
  };
});
const undoFree = (page) => page.locator('.st-board-toast').getByRole('button', { name: 'Undo', exact: true }).evaluate((button) => {
  const box = button.getBoundingClientRect();
  return button.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2));
});

for (const engine of ['Chromium', 'WebKit']) {
  for (const viewport of [{ width: 320, height: 844 }, { width: 390, height: 844 }, { width: 744, height: 960 }, { width: 1440, height: 960 }]) {
    for (const theme of ['light', 'dark']) {
      test(`${engine}: copy recovery stands under the bar's corner in ${theme} at ${viewport.width}px, leaving the toast's Undo free`, async () => {
        await start();
        const errors = [];
        const page = await openRoom({ engine, viewport }, errors);
        try {
          await page.evaluate((theme) => {
            document.documentElement.dataset.theme = theme;
            navigator.clipboard.writeText = async () => { throw new DOMException('private detail', 'NotAllowedError'); };
          }, theme);
          await card(page, 'Read the wind').click();
          await page.getByRole('button', { name: 'Complete', exact: true }).click();
          await page.locator('.st-board-toast').waitFor();
          await page.getByRole('button', { name: 'More' }).click();
          await page.getByRole('menuitem', { name: 'Copy link' }).click();
          const recovery = page.getByRole('region', { name: 'Couldn’t copy link', exact: true });
          await recovery.waitFor();
          await page.evaluate(() => document.fonts.ready);
          assert.deepEqual(await geometry(recovery), { underCorner: true, inside: true, modal: false, controls: [true, true, true] });
          if (process.env.WM_COPY_SCREENSHOTS) await page.screenshot({ path: `${process.env.WM_COPY_SCREENSHOTS}/${engine}-${theme}-${viewport.width}-failure.png` });
          await recovery.getByRole('button', { name: 'Show link' }).click();
          assert.deepEqual(await geometry(recovery), { underCorner: true, inside: true, modal: false, controls: [true, true, true, true] });
          assert.deepEqual(await recovery.getByRole('textbox').evaluate((input) => [getComputedStyle(input).outlineWidth, getComputedStyle(input).outlineStyle]), ['2px', 'solid']);
          if (process.env.WM_COPY_SCREENSHOTS) await page.screenshot({ path: `${process.env.WM_COPY_SCREENSHOTS}/${engine}-${theme}-${viewport.width}-reveal.png` });
          assert.equal(await undoFree(page), true);
          assert.deepEqual(errors, []);
        } finally { await page.context().close(); }
      });
    }
  }

  for (const viewport of [{ width: 568, height: 320 }, { width: 844, height: 390 }]) {
    test(`${engine}: copy recovery scrolls within itself in a short landscape window at ${viewport.width}x${viewport.height}`, async () => {
      await start();
      const errors = [];
      const page = await openRoom({ engine, viewport }, errors);
      try {
        await page.evaluate(() => { navigator.clipboard.writeText = async () => { throw new DOMException('private detail', 'NotAllowedError'); }; });
        await card(page, 'Read the wind').click();
        await page.getByRole('button', { name: 'Complete', exact: true }).click();
        await page.locator('.st-board-toast').waitFor();
        await page.getByRole('button', { name: 'More' }).click();
        await page.getByRole('menuitem', { name: 'Copy link' }).click();
        const recovery = page.getByRole('region', { name: 'Couldn’t copy link', exact: true });
        await recovery.getByRole('button', { name: 'Show link' }).click();
        const field = recovery.getByRole('textbox', { name: 'Step link', exact: true });
        assert.equal(await field.evaluate((node) => node === document.activeElement), true);
        assert.equal(await recovery.evaluate((node) => {
          const box = node.getBoundingClientRect();
          return box.top >= document.querySelector('.st-step-bar').getBoundingClientRect().bottom && box.bottom <= innerHeight;
        }), true);
        await recovery.getByRole('button', { name: 'Select link' }).click();
        assert.deepEqual(await field.evaluate((node) => [node === document.activeElement, node.selectionStart, node.selectionEnd, node.value]), [true, 0, 39, 'https://windmill.test/t/sail#?step=wind']);
        if (process.env.WM_COPY_SCREENSHOTS) await page.screenshot({ path: `${process.env.WM_COPY_SCREENSHOTS}/${engine}-${viewport.width}x${viewport.height}-selected.png` });
        await recovery.hover();
        await page.mouse.wheel(0, -1000);
        await page.waitForFunction(() => {
          const node = document.querySelector('.st-step-copy-recovery button[aria-label="Close"]');
          const box = node.getBoundingClientRect();
          return box.top >= 0 && node.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2));
        }, null, { timeout: 3000 });
        await recovery.getByRole('button', { name: 'Close', exact: true }).click();
        await recovery.waitFor({ state: 'detached' });
        await page.locator('.st-board-toast').getByRole('button', { name: 'Undo', exact: true }).click();
        assert.deepEqual(await calls(page), ['complete wind', 'notify Leave the dock is up next', 'restore wind']);
        assert.deepEqual(errors, []);
      } finally { await page.context().close(); }
    });
  }
}
